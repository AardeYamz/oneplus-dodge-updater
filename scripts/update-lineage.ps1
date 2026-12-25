<#
.SYNOPSIS
  Update the OnePlus 13 (dodge) to the latest LineageOS nightly, then restore MindTheGapps, OrangeFox and
  KernelSU-Next.

.DESCRIPTION
  Run in PowerShell from anywhere. Needs adb and fastboot (current Android SDK Platform-Tools) on PATH, USB
  debugging authorized and the bootloader unlocked. Old adb versions (such as 1.0.39) can fail on the 3 GB zip.
  The overall flow and the manual steps are in docs\update-flow.md.

  What it does:
  - Checks that exactly one device is attached and that it is the dodge, here and before every flash.
  - Stops if the phone is already on the target build. Warns on a major version change.
  - Asks once before downloading, and again before each flash or sideload.
  - Pauses for each step that needs a tap on the phone, until you press Enter.
  - Checks every downloaded file against the SHA-256 the LineageOS API publishes. Keeps an existing file only if it
    matches; otherwise removes it and downloads it again.
  - Requires recovery.img (LineageOS and OrangeFox) to be exactly 104857600 bytes.
  - Flashes a patched init_boot only if it was written after this run pushed the stock one and its vermagic= is
    6.6.x. Saves it as artifacts\images\ksu-patched-init_boot-<date>.img.
  - Stops at the first failed adb or fastboot command.

  A same-major update keeps data. Back up before a major jump (e.g. 24 -> 25).
  To undo root: fastboot flash init_boot artifacts\builds\<major>-<date>\init_boot.img

.PARAMETER Build
  Build date to install (yyyyMMdd), matched against the LineageOS API response. Default: the newest nightly.

.PARAMETER DataRoot
  Folder that holds artifacts\. Default: DODGE_DATA_ROOT from the environment, then from .env at the repo root,
  then the repo root. The script stops if the folder does not exist.

.PARAMETER Device
  LineageOS device codename used in the API and download URLs.

.PARAMETER Gapps
  MindTheGapps zip to sideload. Default: the pinned zip in <DataRoot>\artifacts\mindthegapps\.

.PARAMETER FoxZip
  OrangeFox zip; its recovery.img is extracted to artifacts\fox-extract. Default: the pinned zip in
  <DataRoot>\artifacts\orangefox\.

.PARAMETER KsuPackage
  KernelSU-Next manager package name shown in the on-phone prompt.

.EXAMPLE
  powershell -File scripts\update-lineage.ps1

.EXAMPLE
  powershell -File scripts\update-lineage.ps1 -Build 20261117
#>
[CmdletBinding()]
param(
  [ValidatePattern('^\d{8}$')]
  [string]$Build,
  [string]$DataRoot,
  [string]$Device = 'dodge',
  [string]$Gapps,
  [string]$FoxZip,
  [string]$KsuPackage = 'com.rifsxd.ksunext'
)
$ErrorActionPreference = 'Stop'

# Data root: -DataRoot, else DODGE_DATA_ROOT (env var or .env at the repo root), else the repo root.
if (-not $DataRoot) { $DataRoot = $env:DODGE_DATA_ROOT }
if (-not $DataRoot) {
  $envFile = Join-Path (Split-Path $PSScriptRoot) '.env'
  if (Test-Path $envFile) {
    $line = Get-Content $envFile | Where-Object { $_ -match '^\s*DODGE_DATA_ROOT\s*=' } | Select-Object -First 1
    if ($line) { $DataRoot = ($line -split '=', 2)[1].Trim().Trim('"', "'") }
  }
}
if (-not $DataRoot) { $DataRoot = Split-Path $PSScriptRoot }
if (-not (Test-Path -LiteralPath $DataRoot)) { throw "Data root not found: $DataRoot" }
$Art = Join-Path $DataRoot 'artifacts'
if (-not $Gapps)  { $Gapps  = Join-Path $Art 'mindthegapps\MindTheGapps-17.0.0-arm64-20261006_111038.zip' }
if (-not $FoxZip) { $FoxZip = Join-Path $Art 'orangefox\OrangeFox-R12.0_2-dodge.zip' }

# adb/fastboot safety helpers (exit codes, device guard, sideload check): tested by scripts/test-helpers.ps1.
. "$PSScriptRoot\dodge-helpers.ps1"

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
$current = adb shell getprop ro.lineage.version
$kernel = adb shell uname -r
Write-Host "Installed: $current  | kernel $kernel"
Assert-Dodge

# --- Pick the build ---
# The v2 API lists every file of a build with its SHA-256. Assign before piping: Windows PowerShell 5.1 passes the JSON array on as one object.
$api = Invoke-RestMethod "https://download.lineageos.org/api/v2/devices/$Device/builds"
$rel = $api | Sort-Object datetime -Descending | ForEach-Object { $_.files } |
  Where-Object { $_.filename -match '^lineage-[\w.-]+-signed\.zip$' -and (-not $Build -or $_.filename -match "-$Build-") } | Select-Object -First 1
if (-not $rel) { throw 'Build not found in the API response.' }
$files = ($api | Where-Object { $_.files.filename -contains $rel.filename }).files
$null = $rel.filename -match 'lineage-(\d+)\.(\d+)-(\d{8})'
$major = $Matches[1]; $date = $Matches[3]
if ($current -match [regex]::Escape("$($Matches[1]).$($Matches[2])-$date")) { Write-Host 'Already on this build.'; return }
$curMajor = ($current -split '\.')[0]
Write-Host "Target: $($rel.filename)"
if ($curMajor -ne $major) { Write-Warning "Major version change ($curMajor -> $major). Check the wiki for a required wipe and back up first." }
Confirm-Step 'Proceed with the update?'

# --- Download and verify ---
$dir = "$Art\builds\$major-$date"; New-Item -ItemType Directory -Force $dir, "$Art\lineage" | Out-Null
$zip = "$Art\lineage\$($rel.filename)"
Get-Download $rel.url $zip $rel.sha256
foreach ($img in 'recovery.img', 'init_boot.img', 'build-manifest.xml') {
  $f = $files | Where-Object { $_.filename -eq $img }
  if (-not $f) { throw "The API lists no $img for this build." }
  Get-Download $f.url "$dir\$img" $f.sha256
}
if ((Get-Item "$dir\recovery.img").Length -ne 104857600) { throw 'recovery.img size is wrong.' }

# --- OrangeFox image (extract once; keep out of the Lineage recovery.img) ---
Expand-Archive $FoxZip -DestinationPath "$Art\fox-extract" -Force
if ((Get-Item "$Art\fox-extract\recovery.img").Length -ne 104857600) { throw 'OrangeFox recovery.img is truncated.' }

# --- 1. LineageOS Recovery, then sideload the ROM ---
Confirm-Step 'Flash LineageOS recovery?'
Enter-Bootloader
Invoke-Native fastboot flash recovery "$dir\recovery.img"
Invoke-Native fastboot reboot recovery
Wait-Tap 'On the phone: Apply update -> Apply from ADB'
Wait-Adb 'sideload'
Confirm-Step 'Sideload the LineageOS ROM?'
Invoke-Sideload $zip   # stopping near 47% with "Total xfer: 1.00x" is normal

# --- 2. Switch slot, then GApps ---
Wait-Tap 'On the phone: Advanced -> Reboot to recovery, then Apply update -> Apply from ADB'
Wait-Adb 'sideload'
Confirm-Step 'Sideload MindTheGapps?'
Invoke-Sideload $Gapps   # answer Yes to the signature warning

# --- 3. Boot once ---
Wait-Tap 'On the phone: Reboot system now (first boot takes several minutes)'
Wait-Boot
Write-Host "Booted: $(adb shell getprop ro.lineage.version)"

# --- 4. OrangeFox ---
Confirm-Step 'Flash OrangeFox recovery?'
Enter-Bootloader
Invoke-Native fastboot flash recovery "$Art\fox-extract\recovery.img"
Invoke-Native fastboot reboot; Wait-Boot

# --- 5. KernelSU-Next: patch the new init_boot in the manager ---
$pushedAt = [int64]"$(adb shell date +%s)".Trim()   # phone clock: the patched image must be written after this
Invoke-Native adb push "$dir\init_boot.img" "/sdcard/Download/init_boot_$date.img"
Write-Host "Kernel $(adb shell uname -r) -> KMI android15-6.6 (6.6.x). Set it manually; the manager auto-picks the wrong one."
Wait-Tap "On the phone: $KsuPackage -> Install -> Select and patch a file -> init_boot_$date.img, KMI android15-6.6"
$candidates = @(adb shell "stat -c '%Y %n' /sdcard/Download/kernelsu_next_patched_*.img 2>/dev/null" | ForEach-Object {
  if ("$_" -match '^(\d+) (.+)$') { [pscustomobject]@{ Time = [int64]$Matches[1]; Path = $Matches[2].Trim() } }
} | Where-Object { $_.Time -ge $pushedAt } | Sort-Object Time -Descending)
if (-not $candidates) { throw 'No kernelsu_next_patched_*.img newer than this build''s init_boot push. Patch the pushed init_boot again; older images are never flashed.' }
$patched = $candidates[0].Path
$out = "$Art\images\ksu-patched-init_boot-$date.img"
New-Item -ItemType Directory -Force (Split-Path $out) | Out-Null
Invoke-Native adb pull $patched $out
$ver = [regex]::Matches([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($out)), 'vermagic=[^\x00]{0,40}') | Select-Object -First 1 -ExpandProperty Value
Write-Host $ver
if ($ver -notmatch 'vermagic=6\.6\.') { throw "Wrong KMI in the patched image ($ver). Re-patch with android15-6.6." }
Confirm-Step 'Flash the patched init_boot (KernelSU-Next)?'
Enter-Bootloader
Invoke-Native fastboot flash init_boot $out
Invoke-Native fastboot reboot; Wait-Boot

Write-Host "Done: $(adb shell getprop ro.lineage.version). Open the KernelSU-Next manager and confirm it says Working."
Write-Host "Rollback for root: fastboot flash init_boot $dir\init_boot.img"
