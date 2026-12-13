<#
.SYNOPSIS
  Removes the Toolbox's Rust build output. Dry run unless -Apply.

.DESCRIPTION
  Targets %LOCALAPPDATA%\dodge-toolbox-target and dodge-toolbox-commit-target (build-toolbox.ps1) and toolbox\target (plain cargo) in this
  checkout and its git worktrees. Everything there is rebuilt by the next build, which is then slower.
  Downloads (artifacts\, artifacts.local-copy\, platform-tools\) are never touched, and links are skipped.

.EXAMPLE
  pwsh scripts\clean-caches.ps1          # list what would be removed
.EXAMPLE
  pwsh scripts\clean-caches.ps1 -Apply   # remove it
#>
param([switch]$Apply)
$ErrorActionPreference = 'Stop'

if ($Apply -and (Get-Process cargo, rustc -ErrorAction SilentlyContinue)) { throw 'A Rust build is running; try again when it finishes.' }

$root = Split-Path $PSScriptRoot
$checkouts = @($root) + @(git -C $root worktree list --porcelain 2>$null |
    Where-Object { $_ -like 'worktree *' } | ForEach-Object { $_.Substring(9) })

$targets = @()
if ($env:LOCALAPPDATA) {
    $targets += 'dodge-toolbox-target', 'dodge-toolbox-commit-target' | ForEach-Object { Join-Path $env:LOCALAPPDATA $_ }
}
$targets += $checkouts | ForEach-Object { Join-Path $_ 'toolbox' 'target' }

$total = 0
foreach ($dir in $targets | ForEach-Object { [IO.Path]::GetFullPath($_) } | Sort-Object -Unique) {
    if (-not (Test-Path -LiteralPath $dir)) { continue }
    if ((Get-Item -LiteralPath $dir -Force).LinkType) { Write-Warning "skipped link: $dir"; continue }
    $size = (Get-ChildItem -LiteralPath $dir -Recurse -Force -File -Attributes !ReparsePoint -ErrorAction SilentlyContinue |
        Measure-Object Length -Sum).Sum
    $total += $size
    Write-Host ('{0,8:N2} GB  {1}' -f ($size / 1GB), $dir)
    if ($Apply) { Remove-Item -LiteralPath $dir -Recurse -Force }
}

$verb = if ($Apply) { 'Removed' } else { 'Would remove (run with -Apply)' }
Write-Host ('{0}: {1:N2} GB' -f $verb, ($total / 1GB))
