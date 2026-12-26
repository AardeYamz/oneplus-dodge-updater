<#
.SYNOPSIS
  Update a device to the latest build from a LineageOS-style ROM API, then restore MindTheGapps, OrangeFox and
  KernelSU-Next. Defaults to the OnePlus 13 (dodge) on LineageOS; parameters, environment variables or .env target
  another device or ROM source.

.DESCRIPTION
  Run in PowerShell from anywhere. Needs adb and fastboot (current Android SDK Platform-Tools) on PATH, USB
  debugging authorized and the bootloader unlocked. Old adb versions (such as 1.0.39) can fail on the 3 GB zip.
  The overall flow and the manual steps are in docs\update-flow.md.

  What it does:
  - Checks that exactly one device is attached and that it is the configured device, here and before every flash.
  - Stops if the phone is already on the target build. Warns on a major version change.
  - Asks once before downloading, and again before each flash or sideload.
  - Pauses for each step that needs a tap on the phone, until you press Enter.
  - Checks every downloaded file against the SHA-256 the API publishes. Keeps an existing file only if it
    matches; otherwise removes it and downloads it again.
  - Requires recovery.img (ROM and OrangeFox) to be exactly RecoverySize bytes. 0 skips the check.
  - Flashes a patched init_boot only if it was written after this run pushed the stock one and its vermagic= matches
    Kmi. Saves it as artifacts\images\ksu-patched-init_boot-<date>.img.
  - Stops at the first failed adb or fastboot command.

  Each source can be set with its parameter, then an environment variable (or a KEY=value line in .env at the repo root,
  the same keys the Toolbox reads; see .env.example), then the default. The ROM API must return a LineageOS v2 style
  list of builds, each with datetime and files (filename, url, sha256, size).

  A same-major update keeps data. Back up before a major jump (e.g. 24 -> 25).
  To undo root: fastboot flash init_boot artifacts\builds\<major>-<date>\init_boot.img

.PARAMETER Build
  Build date to install (yyyyMMdd), matched against the ROM API response. Default: the newest build.

.PARAMETER DataRoot
  Folder that holds artifacts\. Default: DODGE_DATA_ROOT from the environment, then from .env at the repo root,
  then the repo root. The script stops if the folder does not exist.

.PARAMETER Device
  Device codename used in the ROM API URL and {device} in RomPattern. Default: dodge (DODGE_DEVICE).

.PARAMETER RomName
  ROM name shown in messages (the Toolbox also matches it in SUSFS release notes). Default: LineageOS
  (DODGE_ROM_NAME).

.PARAMETER RomApi
  Build list URL, with {device} replaced by the codename.
  Default: https://download.lineageos.org/api/v2/devices/{device}/builds (DODGE_ROM_API).

.PARAMETER RomPattern
  Pattern for the ROM zip in the API response: {version} (15 or 15.0), {date} (yyyyMMdd), {device} and * wildcards.
  Default: lineage-{version}-{date}-*-signed.zip (DODGE_ROM_PATTERN).

.PARAMETER VersionProp
  Android property that holds the installed build string. Default: ro.lineage.version (DODGE_VERSION_PROP).

.PARAMETER RomImages
  Comma-separated files to download from each build besides the ROM zip.
  Default: recovery.img,init_boot.img,build-manifest.xml (DODGE_ROM_IMAGES).

.PARAMETER AdbDevices
  Comma-separated accepted ro.product.device values. Default: the dodge names for dodge, else the codename
  (DODGE_DEVICE_ALIASES).

.PARAMETER FastbootProducts
  Comma-separated accepted `fastboot getvar product` values. Default: the adb names, plus sun for dodge
  (DODGE_FASTBOOT_PRODUCTS).

.PARAMETER RecoverySize
  Expected recovery.img size in bytes; 0 skips the check. Default: 104857600 (DODGE_RECOVERY_SIZE).

.PARAMETER Gapps
  GApps zip to sideload. A relative path resolves against DataRoot. Default: the pinned zip in
  <DataRoot>\artifacts\mindthegapps\ (DODGE_GAPPS).

.PARAMETER FoxZip
  OrangeFox zip; its recovery.img is extracted to artifacts\fox-extract. A relative path resolves against DataRoot.
  Default: the pinned zip in <DataRoot>\artifacts\orangefox\ (DODGE_FOX_ZIP).

.PARAMETER KsuPackage
  KernelSU manager package name shown in the on-phone prompt. Default: com.rifsxd.ksunext (DODGE_KSU_PACKAGE).

.PARAMETER KsuPatched
  Pattern of the patched image the manager writes to /sdcard/Download. Default: kernelsu_next_patched_*.img
  (DODGE_KSU_PATCHED).

.PARAMETER Kmi
  KernelSU KMI to select when patching init_boot. Default: android15-6.6 (DODGE_KMI).

.EXAMPLE
  powershell -File scripts\update-lineage.ps1

.EXAMPLE
  powershell -File scripts\update-lineage.ps1 -Build 20261117

.EXAMPLE
  powershell -File scripts\update-lineage.ps1 -Device pixel -RomName PixelOS -VersionProp ro.pixelos.version `
    -RomApi 'https://example.org/api/devices/{device}/builds' -RomPattern 'PixelOS_{device}-{version}-{date}-*.zip'
#>
[CmdletBinding()]
param(
  [ValidatePattern('^\d{8}$')]
  [string]$Build,
  [string]$DataRoot,
  [string]$Device,
  [string]$RomName,
  [string]$RomApi,
  [string]$RomPattern,
  [string]$VersionProp,
  [string]$RomImages,
  [string[]]$AdbDevices,
  [string[]]$FastbootProducts,
  [long]$RecoverySize = -1,
  [string]$Gapps,
  [string]$FoxZip,
  [string]$KsuPackage,
  [string]$KsuPatched,
  [string]$Kmi
)
$ErrorActionPreference = 'Stop'

# adb/fastboot safety helpers (exit codes, device guard, sideload check, ROM name matching): tested by scripts/test-helpers.ps1.
. "$PSScriptRoot\dodge-helpers.ps1"

# .env at the repo root: KEY=value lines. Real environment variables win, like the Toolbox.
$dotEnv = @{}
$envFile = Join-Path (Split-Path $PSScriptRoot) '.env'
if (Test-Path $envFile) {
  foreach ($line in Get-Content $envFile) {
    if ($line -notmatch '^\s*#' -and $line -match '^\s*([A-Za-z0-9_]+)\s*=\s*(.*?)\s*$') {
      $dotEnv[$Matches[1]] = $Matches[2].Trim().Trim('"', "'")
    }
  }
}
function Get-Config([string]$Value, [string]$EnvName, [string]$Default) {
  if ($Value) { return $Value }
  $envValue = [Environment]::GetEnvironmentVariable($EnvName)
  if (-not $envValue -and $dotEnv.ContainsKey($EnvName)) { $envValue = $dotEnv[$EnvName] }
  if ($envValue) { return $envValue }
  return $Default
}

# --- Resolve the device and source profile (parameter, then env/.env, then default) ---
$DataRoot = Get-Config $DataRoot 'DODGE_DATA_ROOT' (Split-Path $PSScriptRoot)
if (-not (Test-Path -LiteralPath $DataRoot)) { throw "Data root not found: $DataRoot" }
$Art = Join-Path $DataRoot 'artifacts'
$Device = Get-Config $Device 'DODGE_DEVICE' 'dodge'
$RomName = Get-Config $RomName 'DODGE_ROM_NAME' 'LineageOS'
$RomApi = Get-Config $RomApi 'DODGE_ROM_API' 'https://download.lineageos.org/api/v2/devices/{device}/builds'
$RomPattern = Get-Config $RomPattern 'DODGE_ROM_PATTERN' 'lineage-{version}-{date}-*-signed.zip'
$VersionProp = Get-Config $VersionProp 'DODGE_VERSION_PROP' 'ro.lineage.version'
$RomImages = Get-Config $RomImages 'DODGE_ROM_IMAGES' 'recovery.img,init_boot.img,build-manifest.xml'
$Gapps = Get-Config $Gapps 'DODGE_GAPPS' 'artifacts\mindthegapps\MindTheGapps-17.0.0-arm64-20261006_111038.zip'
$FoxZip = Get-Config $FoxZip 'DODGE_FOX_ZIP' 'artifacts\orangefox\OrangeFox-R12.0_2-dodge.zip'
# Relative paths (defaults or .env) resolve against the data root, like the Toolbox.
if (-not [IO.Path]::IsPathRooted($Gapps)) { $Gapps = Join-Path $DataRoot $Gapps }
if (-not [IO.Path]::IsPathRooted($FoxZip)) { $FoxZip = Join-Path $DataRoot $FoxZip }
$KsuPackage = Get-Config $KsuPackage 'DODGE_KSU_PACKAGE' 'com.rifsxd.ksunext'
$KsuPatched = Get-Config $KsuPatched 'DODGE_KSU_PATCHED' 'kernelsu_next_patched_*.img'
$Kmi = Get-Config $Kmi 'DODGE_KMI' 'android15-6.6'
if ($RecoverySize -lt 0) { $RecoverySize = [long](Get-Config '' 'DODGE_RECOVERY_SIZE' '104857600') }
if ($RomPattern -notmatch '\{version\}' -or $RomPattern -notmatch '\{date\}') { throw 'RomPattern must contain {version} and {date}.' }
if ($KsuPatched -notmatch '^[A-Za-z0-9._*-]+$') { throw "KsuPatched must be a plain file pattern without folders: $KsuPatched" }
$kmiWant = ($Kmi -split '-')[-1]
# The default OrangeFox zip is built for the dodge only: never flash it on another device.
if ($Device -ne 'dodge' -and (Split-Path $FoxZip -Leaf) -eq 'OrangeFox-R12.0_2-dodge.zip') {
  throw "The default OrangeFox zip is for dodge, not $Device. Pass -FoxZip or set DODGE_FOX_ZIP."
}

# Device names Assert-Device accepts: parameter, then env/.env, then the defaults for the codename.
if (-not $AdbDevices) {
  $fallback = if ($Device -eq 'dodge') { 'dodge,OP5D55L1,OP5D0DL1' } else { $Device }
  $AdbDevices = @((Get-Config '' 'DODGE_DEVICE_ALIASES' $fallback) -split '[,\s]+' | Where-Object { $_ })
} else {
  $AdbDevices = @(($AdbDevices -join ',') -split '[,\s]+' | Where-Object { $_ })
}
if (-not $FastbootProducts) {
  $fallback = if ($Device -eq 'dodge') { "$($AdbDevices -join ','),sun" } else { $AdbDevices -join ',' }
  $FastbootProducts = @((Get-Config '' 'DODGE_FASTBOOT_PRODUCTS' $fallback) -split '[,\s]+' | Where-Object { $_ })
} else {
  $FastbootProducts = @(($FastbootProducts -join ',') -split '[,\s]+' | Where-Object { $_ })
}
$images = @($RomImages -split '[,\s]+' | Where-Object { $_ })

function Confirm-Step($msg) {
  if ((Read-Host "$msg [y/N]") -ne 'y') { throw 'Stopped by user.' }
}
function Wait-Tap($msg) { Read-Host "$msg, then press Enter" | Out-Null }
function Wait-Adb($state) {
  for ($i = 0; $i -lt 60; $i++) {
    if ((adb devices) -match "\s$state$") { return }
    Start-Sleep 3
  }
  throw "Phone never reached adb state '$state'."
}
function Wait-Boot {
  $deadline = (Get-Date).AddMinutes(20)
  while ((adb shell getprop sys.boot_completed 2>$null) -notmatch '1') {
    if ((Get-Date) -gt $deadline) { throw 'The phone did not finish booting within 20 minutes.' }
    Start-Sleep 5
  }
}

# --- Preflight ---
foreach ($t in 'adb', 'fastboot') { if (-not (Get-Command $t -ErrorAction SilentlyContinue)) { throw "$t not on PATH." } }
$state = (adb devices | Select-String "`tdevice$")
if (-not $state) { throw 'No authorized adb device. Unlock the phone and accept the USB debugging prompt.' }
$current = "$(adb shell getprop $VersionProp)".Trim()
$kernel = "$(adb shell uname -r)".Trim()
Write-Host "Installed: $current  | kernel $kernel"
Assert-Device

# --- Pick the build ---
# The v2 API lists every file of a build with its SHA-256. Assign before piping: Windows PowerShell 5.1 passes the JSON array on as one object.
$api = Invoke-RestMethod $RomApi.Replace('{device}', $Device)
$rel = $api | Sort-Object datetime -Descending | ForEach-Object { $_.files } |
  Where-Object {
    $match = Get-RomMatch $RomPattern $_.filename $Device
    $match -and (-not $Build -or $match.Date -eq $Build)
  } | Select-Object -First 1
if (-not $rel) { throw 'Build not found in the API response.' }
$rom = Get-RomMatch $RomPattern $rel.filename $Device
$version = $rom.Version; $date = $rom.Date; $major = ($version -split '\.')[0]
$files = ($api | Where-Object { $_.files.filename -contains $rel.filename }).files
if ($current -match [regex]::Escape("$version-$date")) { Write-Host 'Already on this build.'; return }
Write-Host "Target: $($rel.filename)"
if ($current -and (($current -split '[^0-9A-Za-z]+') -notcontains $major)) {
  Write-Warning "Major version change ($current -> $version). Check the ROM's upgrade guide for a required wipe and back up first."
}
Confirm-Step 'Proceed with the update?'

# --- Download and verify ---
$dir = Join-Path $Art "builds\$major-$date"; New-Item -ItemType Directory -Force $dir, (Join-Path $Art 'lineage') | Out-Null
$zip = Join-Path $Art "lineage\$($rel.filename)"
Get-Download $rel.url $zip $rel.sha256
foreach ($img in $images) {
  $f = $files | Where-Object { $_.filename -eq $img }
  if (-not $f) { throw "The API lists no $img for this build." }
  Get-Download $f.url (Join-Path $dir $img) $f.sha256
}
if ($RecoverySize -gt 0) {
  $rec = Join-Path $dir 'recovery.img'
  if (-not (Test-Path $rec)) { throw 'recovery.img was not downloaded. Add recovery.img to -RomImages.' }
  if ((Get-Item $rec).Length -ne $RecoverySize) { throw "recovery.img size is wrong (expected $RecoverySize bytes)." }
}

# --- OrangeFox image (extract once; keep out of the ROM recovery.img) ---
$foxDir = Join-Path $Art 'fox-extract'
Expand-Archive $FoxZip -DestinationPath $foxDir -Force
if ($RecoverySize -gt 0 -and (Get-Item (Join-Path $foxDir 'recovery.img')).Length -ne $RecoverySize) { throw 'OrangeFox recovery.img is truncated.' }

# --- 1. ROM Recovery, then sideload the ROM ---
Confirm-Step "Flash $RomName recovery?"
Enter-Bootloader
Invoke-Native fastboot flash recovery (Join-Path $dir 'recovery.img')
Invoke-Native fastboot reboot recovery
Wait-Tap 'On the phone: Apply update -> Apply from ADB'
Wait-Adb 'sideload'
Confirm-Step "Sideload the $RomName ROM?"
Invoke-Sideload $zip   # stopping near 47% with "Total xfer: 1.00x" is normal

# --- 2. Switch slot, then GApps ---
Wait-Tap 'On the phone: Advanced -> Reboot to recovery, then Apply update -> Apply from ADB'
Wait-Adb 'sideload'
Confirm-Step 'Sideload the GApps zip?'
Invoke-Sideload $Gapps   # answer Yes to the signature warning

# --- 3. Boot once ---
Wait-Tap 'On the phone: Reboot system now (first boot takes several minutes)'
Wait-Boot
Write-Host "Booted: $(adb shell getprop $VersionProp)"

# --- 4. OrangeFox ---
Confirm-Step 'Flash OrangeFox recovery?'
Enter-Bootloader
Invoke-Native fastboot flash recovery (Join-Path $foxDir 'recovery.img')
Invoke-Native fastboot reboot; Wait-Boot

# --- 5. KernelSU-Next: patch the new init_boot in the manager ---
$pushedAt = [int64]"$(adb shell date +%s)".Trim()   # phone clock: the patched image must be written after this
Invoke-Native adb push (Join-Path $dir 'init_boot.img') "/sdcard/Download/init_boot_$date.img"
Write-Host "Kernel $(adb shell uname -r) -> KMI $Kmi ($kmiWant.x). Set it manually; the manager auto-picks the wrong one."
Wait-Tap "On the phone: $KsuPackage -> Install -> Select and patch a file -> init_boot_$date.img, KMI $Kmi"
$candidates = @(adb shell "stat -c '%Y %n' /sdcard/Download/$KsuPatched 2>/dev/null" | ForEach-Object {
  if ("$_" -match '^(\d+) (.+)$') { [pscustomobject]@{ Time = [int64]$Matches[1]; Path = $Matches[2].Trim() } }
} | Where-Object { $_.Time -ge $pushedAt } | Sort-Object Time -Descending)
if (-not $candidates) { throw "No $KsuPatched newer than this build's init_boot push. Patch the pushed init_boot again; older images are never flashed." }
$patched = $candidates[0].Path
$out = Join-Path $Art "images\ksu-patched-init_boot-$date.img"
New-Item -ItemType Directory -Force (Split-Path $out) | Out-Null
Invoke-Native adb pull $patched $out
$ver = [regex]::Matches([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($out)), 'vermagic=[^\x00]{0,40}') | Select-Object -First 1 -ExpandProperty Value
Write-Host $ver
if ($ver -notmatch "vermagic=$([regex]::Escape($kmiWant))\.") { throw "Wrong KMI in the patched image ($ver). Re-patch with $Kmi." }
Confirm-Step 'Flash the patched init_boot (KernelSU-Next)?'
Enter-Bootloader
Invoke-Native fastboot flash init_boot $out
Invoke-Native fastboot reboot; Wait-Boot

Write-Host "Done: $(adb shell getprop $VersionProp). Open the KernelSU-Next manager and confirm it says Working."
Write-Host "Rollback for root: fastboot flash init_boot $(Join-Path $dir 'init_boot.img')"
