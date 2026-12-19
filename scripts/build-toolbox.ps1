<#
.SYNOPSIS
  Builds the portable Dodge Toolbox exe.

.DESCRIPTION
  The Toolbox is written in Rust with Tauri (https://tauri.app). Its page (toolbox\ui\) is drawn by the WebView2
  runtime that ships with Windows 10/11, so the exe is a few MB; toolbox\src\ does the phone, network and disk work.
  Needs Rust with the MSVC toolchain (https://rustup.rs).

  Runs cargo build with output in %LOCALAPPDATA%\dodge-toolbox-target, then copies "Dodge Toolbox <version> <yyyy-MM-dd-HHmm>.exe" (UTC build time) to
  the repo root. Keep the exe there so it finds artifacts\ and scripts\.

  Theme: ui\theme\ is not committed. Every cargo build first runs toolbox\build.rs, which downloads the version
  pinned in toolbox\theme.json from https://theme.yannislam.org, checks each file's SHA-256 (needs a network
  connection the first time) and renders the window and exe icon from the theme's favicon.svg. Setting
  DODGE_SKIP_THEME=1 builds without the theme, for offline compile checks only.

  Without this script: "cargo run" in toolbox\ starts a dev build, and "cargo build --release" writes
  toolbox\target\release\dodge-toolbox.exe.

.PARAMETER Commit
  Build a commit, tag or branch (anything git accepts, e.g. 2d4f596, v0.29.0, origin/main) instead of the files in
  this checkout, which are left as they are. It is checked out in %LOCALAPPDATA%\dodge-toolbox-commit-src for the
  build, with its own theme pin, and the exe is named "Dodge Toolbox <version> <yyyy-MM-dd-HHmm> <short sha>.exe". Cannot be combined
  with -BumpTheme.

.PARAMETER Tag
  Build a released version by its tag, like picking an image tag: 0.25.0 (or v0.25.0), or latest for the newest
  one. Works like -Commit, and cannot be combined with it. 0.2.0 no longer builds: the theme version it pins is not
  published any more.

.PARAMETER ListTags
  List the released versions that -Tag accepts, newest first, and build nothing.

.PARAMETER Fast
  Quicker build (no LTO, fewer optimizations) with a slightly larger exe. For local testing.

.PARAMETER BumpTheme
  Pin the newest published theme version in toolbox\theme.json before building.

.EXAMPLE
  pwsh scripts\build-toolbox.ps1 -Fast
.EXAMPLE
  pwsh scripts\build-toolbox.ps1 -Tag 0.25.0
.EXAMPLE
  pwsh scripts\build-toolbox.ps1 -ListTags
.EXAMPLE
  pwsh scripts\build-toolbox.ps1 -Commit 2d4f596
#>
param(
    [switch]$Fast,
    [switch]$BumpTheme,
    [string]$Commit,
    [string]$Tag,
    [switch]$ListTags
)
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot
$app  = Join-Path $root 'toolbox'
# Build on the local disk: the target tree is thousands of small files, slow on a network or external drive.
$out  = Join-Path $env:LOCALAPPDATA 'dodge-toolbox-target'

# Released versions: the vX.Y.Z tags the Version workflow puts on main, newest first.
function Get-ReleaseTag {
    git -C $root fetch --quiet --tags origin
    if ($LASTEXITCODE) { Write-Warning 'Could not fetch tags; using the ones already here' }
    git -C $root tag --list 'v*' --sort=-v:refname | Where-Object { $_ -match '^v\d+\.\d+\.\d+$' }
}

if ($ListTags) {
    Get-ReleaseTag | ForEach-Object { git -C $root log -1 --format="$_  %ad  %s" --date=short $_ }
    return
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'cargo not found: install Rust from https://rustup.rs' }

if ($Commit -and $Tag) { throw 'Use -Commit or -Tag, not both' }
if (($Commit -or $Tag) -and $BumpTheme) { throw '-BumpTheme changes this checkout, so it cannot be used with -Commit or -Tag' }
if ($Tag) {
    $tags = @(Get-ReleaseTag)
    $name = if ($Tag -eq 'latest') { $tags[0] } else { "v$($Tag -replace '^v')" }
    if (-not $name -or $name -notin $tags) { throw "No released version '$Tag': run with -ListTags to see them" }
    $Commit = "refs/tags/$name"
}

if ($BumpTheme) {
    $base = 'https://theme.yannislam.org'
    $versions = Invoke-RestMethod "$base/versions.json"
    $latest = $versions.PSObject.Properties.Name | Sort-Object | Select-Object -Last 1  # v + UTC timestamp sorts as text
    $files = 'yl-theme.css', 'yl-theme.js', 'favicon.svg' | ForEach-Object { "    `"$_`": `"$($versions.$latest.$_)`"" }
    $json = "{`n  `"version`": `"$latest`",`n  `"files`": {`n$($files -join ",`n")`n  }`n}`n"
    [IO.File]::WriteAllText((Join-Path $app 'theme.json'), $json)
    Write-Host "pinned $latest"
}

$suffix = ''
$source = $null
if ($Commit) {
    $sha = git -C $root rev-parse --verify --quiet "$Commit^{commit}"
    if (-not $sha) {
        git -C $root fetch --quiet --tags origin
        $sha = git -C $root rev-parse --verify --quiet "$Commit^{commit}"
    }
    if (-not $sha) { throw "Unknown commit: $Commit" }
    $suffix = " $(git -C $root rev-parse --short $sha)"

    # Fixed paths, apart from the normal build's: Tauri's build output records where the source was.
    $source = Join-Path $env:LOCALAPPDATA 'dodge-toolbox-commit-src'
    $out    = Join-Path $env:LOCALAPPDATA 'dodge-toolbox-commit-target'
    if (Test-Path -LiteralPath $source) { git -C $root worktree remove --force $source }  # left by a stopped build
    git -C $root worktree prune
    git -C $root worktree add --quiet --detach $source $sha
    if ($LASTEXITCODE) { throw "Could not check out $Commit into $source" }
}

try {
    if ($source) {
        # The licensed fonts are never committed, so bring along this checkout's copy if it has one.
        $fonts = Join-Path $app 'ui' 'theme' 'yl-fonts.css'
        $app = Join-Path $source 'toolbox'
        if (Test-Path -LiteralPath $fonts) {
            $theme = New-Item -ItemType Directory -Force (Join-Path $app 'ui' 'theme')
            Copy-Item -LiteralPath $fonts $theme
        }
    }

    # build.rs fetches the pinned theme (SHA-256 checked) and renders the icon before compiling.
    $profile = if ($Fast) { 'fast' } else { 'release' }
    cargo build --manifest-path (Join-Path $app 'Cargo.toml') --profile $profile --locked --target-dir $out
    if ($LASTEXITCODE) { throw 'cargo build failed' }

    $version = (Select-String -LiteralPath (Join-Path $app 'Cargo.toml') -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
    # Releases up to 0.12.0 were tagged without a version bump in the code, so the tag is the name to go by.
    if ($Tag) { $version = $name.TrimStart('v') }

    $exe = Join-Path $out "$profile\dodge-toolbox.exe"
    if (-not (Test-Path -LiteralPath $exe)) { throw "Build produced no exe at $exe" }

    # The exe looks for artifacts\ and scripts\ next to itself.
    $stamp = (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd-HHmm')
    $dest = Join-Path $root "Dodge Toolbox $version $stamp$suffix.exe"
    Copy-Item -LiteralPath $exe $dest -Force
    Write-Host "Built: $dest" -ForegroundColor Green
}
finally {
    if ($source) { git -C $root worktree remove --force $source }
}
