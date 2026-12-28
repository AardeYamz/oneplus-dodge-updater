# Update flow

How an update runs, whether through `scripts\update-lineage.ps1`, the Dodge Toolbox or by hand. Script parameters and behaviour are documented in the scripts themselves (`Get-Help .\scripts\update-lineage.ps1 -Full`).

LineageOS documentation for this device:

- [Device page (dodge)](https://wiki.lineageos.org/devices/dodge/)
- [Install guide](https://wiki.lineageos.org/devices/dodge/install/)
- [Upgrade guide](https://wiki.lineageos.org/devices/dodge/upgrade/) (check it for required wipes on a major jump)
- [Nightly builds](https://download.lineageos.org/devices/dodge/builds)

A same-major update keeps data. Back up before a major jump (e.g. 24 -> 25).

## Data folder

The repo root by default, or `DODGE_DATA_ROOT` (see `.env.example`).

```
artifacts/                 downloads and flash images (gitignored)
  builds/<major>-<date>/   recovery.img, init_boot.img, build-manifest.xml
  lineage/ mindthegapps/ orangefox/ kernelsu-next/   zips and APKs
  fox-extract/             unzipped OrangeFox recovery.img
  images/                  patched init_boot images, loose images
  archives/                other downloaded bundles
platform-tools/            adb / fastboot (gitignored)
```

## Other devices and ROM sources

Defaults target `dodge` with LineageOS. Every source is configurable: in Toolbox **Settings**, in `.env` (same keys as `.env.example`), or as a `scripts\update-lineage.ps1` parameter. The ROM API must return a LineageOS v2 style response: a list of builds, each with `datetime` and `files` (`filename`, `url`, `sha256`, `size`).

| What                                                     | Setting / env                                  | Script parameter    | Default                                                         |
| -------------------------------------------------------- | ---------------------------------------------- | ------------------- | --------------------------------------------------------------- |
| Device codename                                          | `device` / `DODGE_DEVICE`                      | `-Device`           | `dodge`                                                         |
| ROM name (also matched in SUSFS release notes)           | `romName` / `DODGE_ROM_NAME`                   | `-RomName`          | `LineageOS`                                                     |
| Build list URL (`{device}` is replaced)                  | `romApi` / `DODGE_ROM_API`                     | `-RomApi`           | `https://download.lineageos.org/api/v2/devices/{device}/builds` |
| ROM zip pattern (`{version}`, `{date}`, `{device}`, `*`) | `romZipPattern` / `DODGE_ROM_PATTERN`          | `-RomPattern`       | `lineage-{version}-{date}-*-signed.zip`                         |
| Installed version property                               | `versionProp` / `DODGE_VERSION_PROP`           | `-VersionProp`      | `ro.lineage.version`                                            |
| Extra files per build                                    | `romImages` / `DODGE_ROM_IMAGES`               | `-RomImages`        | `recovery.img,init_boot.img,build-manifest.xml`                 |
| Accepted adb device names                                | `deviceAliases` / `DODGE_DEVICE_ALIASES`       | `-AdbDevices`       | `dodge,OP5D55L1,OP5D0DL1`                                       |
| Accepted fastboot product names                          | `fastbootProducts` / `DODGE_FASTBOOT_PRODUCTS` | `-FastbootProducts` | adb names + `sun`                                               |
| `recovery.img` size in bytes (`0` skips)                 | `recoverySize` / `DODGE_RECOVERY_SIZE`         | `-RecoverySize`     | `104857600`                                                     |
| GApps zip                                                | `gapps` / `DODGE_GAPPS`                        | `-Gapps`            | MindTheGapps zip in `artifacts\mindthegapps\`                   |
| OrangeFox zip                                            | `foxZip` / `DODGE_FOX_ZIP`                     | `-FoxZip`           | OrangeFox zip in `artifacts\orangefox\`                         |
| KernelSU manager package                                 | `ksuPackage` / `DODGE_KSU_PACKAGE`             | `-KsuPackage`       | `com.rifsxd.ksunext`                                            |
| Patched image pattern                                    | `ksuPatched` / `DODGE_KSU_PATCHED`             | `-KsuPatched`       | `kernelsu_next_patched_*.img`                                   |
| KernelSU KMI                                             | `kmi` / `DODGE_KMI`                            | `-Kmi`              | `android15-6.6`                                                 |
| SUSFS kernel releases URL                                | `susfsReleases` / `DODGE_SUSFS_RELEASES`       | —                   | hot-YUser/OP13_AOSP_KernelSU_SUSFS releases                     |

Pattern example for another ROM: `PixelOS_{device}-{version}-{date}-*.zip`. `{version}` matches `15` or `15.0`; `{date}` is 8 digits. The ROM zip is filtered from the API files by this pattern, the other files are downloaded by name (the list must include `recovery.img` and `init_boot.img`), and the device guard accepts only the configured adb and fastboot names. The default OrangeFox zip is refused for any device other than `dodge`: set your own.

## Steps

```mermaid
flowchart LR
    S1[Preflight] --> S2[Pick build] --> Q{Already<br/>on it?}
    Q -- yes --> X[Stop]
    Q -- no --> S3[Confirm] --> S4[Download<br/>and verify] --> S5[Extract<br/>OrangeFox] --> S6[1. Lineage<br/>recovery + ROM] --> S7[2. Switch slot<br/>+ GApps] --> S8[3. First<br/>boot] --> S9[4. OrangeFox] --> S10[5. Patch<br/>init_boot] --> S11[Flash<br/>and reboot] --> D[Done]
```

| Step                      | What happens                                                                                                                                                                                                                         |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Preflight                 | Checks `adb`/`fastboot` are in `platform-tools` (no `PATH` fallback) and an authorized device is connected, and that it is the dodge (checked again before every flash); reads the installed build and kernel.                       |
| Pick build                | Queries the LineageOS API for the newest nightly (or the date you give). The script stops if the phone is already on it; warns on a major version change.                                                                            |
| Confirm                   | The script asks once before anything is downloaded, and again before each flash or sideload. The Toolbox asks before each reboot or flash.                                                                                           |
| Download and verify       | Fetches the ROM zip, `recovery.img`, `init_boot.img` and `build-manifest.xml`; checks each against the SHA-256 the LineageOS API publishes, and the `recovery.img` size. A file that does not match is removed and downloaded again. |
| Extract OrangeFox         | Unzips OrangeFox's `recovery.img` into `fox-extract` and checks its size.                                                                                                                                                            |
| 1. Lineage recovery + ROM | Flashes LineageOS Recovery, then sideloads the ROM (tap **Apply from ADB** first).                                                                                                                                                   |
| 2. Switch slot + GApps    | Reboots to recovery to land on the new slot, then sideloads MindTheGapps.                                                                                                                                                            |
| 3. First boot             | Reboots to system once and waits for boot to complete.                                                                                                                                                                               |
| 4. OrangeFox              | Flashes the OrangeFox recovery (after the ROM, since the ROM zip can overwrite the recovery).                                                                                                                                        |
| 5. Patch init_boot        | Pushes the new `init_boot.img` and patches it with KernelSU-Next for KMI `android15-6.6` (the Toolbox runs `ksud` from the manager APK on the phone; by hand, use the manager UI); pulls it and checks `vermagic=` is 6.6.x.         |
| Flash and reboot          | Flashes the patched `init_boot`, reboots, and you confirm the manager says **Working**.                                                                                                                                              |

`init_boot` is replaced on every update, so KernelSU-Next is re-patched each time.

## Dodge Toolbox

A Windows app that runs the same sequence one button at a time, with a live log.

1. Open **Settings** and check the platform-tools folder. The header shows the adb version and warns if it is the known-bad 1.0.39. Set the app folder there if the exe is not in the repo root. Saved settings (`%APPDATA%\Dodge Toolbox\settings.json`) win over `.env`.
2. Click **Refresh** to see the phone's state (`device`, `sideload`, `fastboot`...), build, kernel and slot.
3. In **Pick the build**, choose the newest nightly, another one from the dropdown, or **Choose file…** for a ROM zip you already downloaded, then click **Run**. A chosen file must keep its original name and be a nightly the API still lists; it is checked against the published SHA-256 in **Download and verify** and never removed.
4. Run the steps top to bottom, or use **Autorun all steps** from any step. Yellow boxes say what to tap on the phone _before_ clicking Run. Steps that reboot or flash ask first, including in autorun. **Patch init_boot with KernelSU-Next** runs the `ksud` binary from the installed manager APK on the phone (no root, no manager taps); set **KernelSU-Next manager APK** in Settings to use a local APK instead of pulling the installed one. The flow ends by swapping in a KernelSU-Next + SUSFS kernel (see susfs-flash-guide.md); if none is released for the new kernel yet, it stops at **Build SUSFS boot.img** and the phone stays rooted through init_boot. Unlike the script, the Toolbox does not stop when the phone is already on the picked build; it says so in the log.

**Cancel** stops the running command, download or wait. A `fastboot flash` still running after 30 seconds asks whether to stop it, as does an `adb sideload` with no new output for 2.5 minutes (6 minutes once it reaches 45%, where the phone installs in silence); both ask again every 2 minutes if you keep waiting. A step that fails offers **Retry** (not after **Cancel**), and an autorun carries on from it. Log lines start with the local time (command output is left as it is), and a timer at the top right shows how long the last step or autorun took. Every command and step logs how long it took and appends it to `artifacts	imings.csv` in the data folder, with the longest gap in its output, to tune those delays from. **Quick actions** has reboot buttons, a box for one-off `adb`/`fastboot` commands, a button that opens `scripts\update-lineage.ps1` in a PowerShell window, and one that opens the data folder. A failed sideload or command shows as failed.

The command box runs only these, and refuses everything else, including options such as `-s`:

- `adb`: `devices`, `version`, `get-state`, `get-serialno`, `logcat -d`, `reboot`, `shell getprop`, `shell uname`, `push <file> /sdcard/...`, `pull`, `install`, `sideload`
- `fastboot`: `devices`, `--version`, `getvar`, `reboot`, and `flash recovery|init_boot <image>` after the device check

## Manual flash

These are the steps the script and the Toolbox automate. In the examples, `<major>-<date>` is the build folder, e.g. the LineageOS major version and the build date.

Run in PowerShell from the data folder (the repo root by default), with `platform-tools` in it. Always put `.\platform-tools\` in front of `adb.exe` and `fastboot.exe`, so an older `adb` elsewhere on `PATH` is not picked up. Get the latest from [Android SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools).

Files (all builds must match), under `artifacts\`:

- `builds\<major>-<date>\` and `lineage\lineage-<version>-<date>-nightly-dodge-signed.zip`
- `mindthegapps\MindTheGapps-<version>-arm64-<stamp>.zip` (the version must match the Android version of the LineageOS build)
- `orangefox\OrangeFox-<version>-dodge.zip` (the newest release for `dodge` from the [OrangeFox download page](https://orangefox.download/device/dodge))

Order: LineageOS, then MindTheGapps, then OrangeFox. The LineageOS zip can overwrite the recovery, so OrangeFox goes on after it.

### 0. Prepare OrangeFox's recovery.img (once)

Download the zip from the [OrangeFox download page for dodge](https://orangefox.download/device/dodge); see the [OrangeFox installation guide](https://wiki.orangefox.tech/en/guides/installing_orangefox) for the general procedure.

Extract into its own folder so it doesn't overwrite LineageOS's `recovery.img`:

```powershell
Expand-Archive "artifacts\orangefox\OrangeFox-<version>-dodge.zip" -DestinationPath "artifacts\fox-extract" -Force
(Get-Item "artifacts\fox-extract\recovery.img").Length
```

The size must print `104857600`. If not, the extraction was cut short; do not flash it.

### 1. Install LineageOS (from LineageOS Recovery)

No wipe if you're upgrading from an earlier LineageOS. Wipe (Factory reset) only when coming from OxygenOS.

On the phone: **Apply update -> Apply from ADB**.

```powershell
.\platform-tools\adb.exe devices
.\platform-tools\adb.exe sideload "artifacts\lineage\lineage-<version>-<date>-nightly-dodge-signed.zip"
```

`devices` must list the phone as `sideload`. Stopping at about 47% with `Total xfer: 1.00x` is normal. Wait for the phone to say it finished.

### 2. Switch slot

Do not reboot to system yet. On the phone: **Advanced -> Reboot to recovery**. This puts you on the slot LineageOS was installed to, so the GApps go to the right place.

### 3. Install MindTheGapps

On the phone: **Apply update -> Apply from ADB**.

```powershell
.\platform-tools\adb.exe devices
.\platform-tools\adb.exe sideload "artifacts\mindthegapps\MindTheGapps-<version>-arm64-<stamp>.zip"
```

When recovery says it can't verify the signature, choose **Yes**. That's expected.

### 4. Boot into the system once

Tap **Reboot system now**. The first boot can take several minutes. Confirm LineageOS and Google apps work before continuing.

### 5. Install OrangeFox

```powershell
.\platform-tools\adb.exe reboot bootloader
.\platform-tools\fastboot.exe devices
.\platform-tools\fastboot.exe flash recovery artifacts\fox-extract\recovery.img
.\platform-tools\fastboot.exe reboot recovery
```

This replaces LineageOS Recovery with OrangeFox and keeps your data. If it doesn't land in OrangeFox, use the volume keys in the bootloader menu to pick **Recovery mode**.

To go back to LineageOS Recovery: `.\platform-tools\fastboot.exe flash recovery artifacts\builds\<major>-<date>\recovery.img`

### 6. Install KernelSU-Next (LKM, patch init_boot)

Use the [latest KernelSU-Next release](https://github.com/KernelSU-Next/KernelSU-Next/releases/latest). Needs a GKI kernel. LineageOS must already be installed and booting. The "installation" page on kernelsu-next.github.io is for building into kernel source; it does not apply here.

1. Check the kernel: `.\platform-tools\adb.exe shell uname -r`. This phone reports `6.6.x-4k-...`, so the KMI is **android15-6.6**. If the kernel is not GKI, stop.
2. Download the manager APK `KernelSU_Next_v<version>_<build>-release.apk` from the release page (saved in `artifacts\kernelsu-next\`).
3. Install it and push the `init_boot.img` from the same LineageOS build:
   ```powershell
   .\platform-tools\adb.exe install "artifacts\kernelsu-next\KernelSU_Next_v<version>_<build>-release.apk"
   .\platform-tools\adb.exe push "artifacts\builds\<major>-<date>\init_boot.img" /sdcard/Download/
   ```
4. In the manager: **Install -> Select and patch a file** -> pick `init_boot.img`.
   **Choose the KMI manually: `android15-6.6`.** The manager auto-picks by Android version, so on Android 17 it chose `android17-6.18`. That module can't load on a 6.6 kernel, and the manager then says "not installed, click to install".
5. Pull the patched image (use the filename the manager shows, one per KMI you patch):
   ```powershell
   .\platform-tools\adb.exe pull /sdcard/Download/<patched-file>.img artifacts\images\ksu-patched-init_boot-<date>.img
   ```
   Optional check that the embedded module matches the kernel: search the image for the `vermagic=` string. The right one reads `vermagic=6.6.x-4k...`. A 6.12 or 6.18 value is the wrong KMI.
6. Flash it:
   ```powershell
   .\platform-tools\adb.exe reboot bootloader
   .\platform-tools\fastboot.exe flash init_boot artifacts\images\ksu-patched-init_boot-<date>.img
   .\platform-tools\fastboot.exe reboot
   ```
7. Open the manager. It should show **Working**. The module only needs to match the kernel's KMI, not the exact 6.6.x patch level.

Backup/undo: the original `artifacts\builds\<major>-<date>\init_boot.img` is the backup. To undo, flash it back with `fastboot flash init_boot`. After every LineageOS update, `init_boot` is replaced, so repeat steps 4-6 with the new build's `init_boot.img`.

Result: KernelSU-Next (LKM, android15-6.6) confirmed working. Saved files in `artifacts\kernelsu-next\`: the APK, the working patched image, and the stock backup.

## Known issues

- `fastboot boot artifacts\fox-extract\recovery.img` transferred the image but failed with `usb_read failed ... (31)`. Use `fastboot flash recovery` instead (step 5).
- Mind the build folder name: use the full `<major>-<date>`, not a truncated date.
- Don't run `fastboot -w`, `fastboot erase userdata`, or "Format data" in recovery unless you mean to wipe the phone.
- KernelSU-Next says "not installed" after flashing: the patch used the wrong KMI (auto-picked `android17-6.18`). Re-patch with `android15-6.6` and reflash (step 6).
- adb has no root on this device (`su` is inaccessible), so KernelSU module installs/config have to be done through the manager app's UI, not adb/Termux commands.
- If any step errors, stop and note the exact output and what the phone's screen shows.
