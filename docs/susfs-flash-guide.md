# Flashing a SUSFS kernel on dodge (OnePlus 13, CPH2655)

A runbook for replacing the stock LineageOS kernel with a KernelSU-Next + **SUSFS** kernel, so root-hiding tools (`sus_mount`, `sus_path`, per-app `umount`) are available. Worked out in [play-integrity-troubleshooting-log.md](play-integrity-troubleshooting-log.md) (2026-12-15).

> **What SUSFS buys you:** it can hide module mounts and paths from a local detector (the Duck Detector **Mount** and **Custom ROM** cards). It does **not** change Play Integrity (stays **Basic** on a shared-pool software keybox), and it does **not** fix the **TEE/StrongBox**, **Zygisk/ptrace**, or **SELinux KSU-context** detections. Weigh the bootloop risk against a local-detector-only payoff.

The toolbox does steps 2-4 as part of its main flow, after the KernelSU-Next step: **Back up boot**, **Build SUSFS boot.img** (downloads the matching kernel, checks its SHA-256, repacks it), **Flash SUSFS boot**, **Check SUSFS**. Step 7 is **Roll back to backup** under Advanced. The commands below are the manual equivalent.

## 0. Prerequisites

- Bootloader unlocked (this device already is; `verifiedbootstate` shows `orange` under the PIF spoof).
- `fastboot` and `adb` on the PC; root (`su`) on the phone; `magiskboot` (ships at `/data/adb/ksu/bin/magiskboot`).
- Know the running kernel: `adb shell uname -r` → e.g. `6.6.144-4k-g<commit>`. The SUSFS kernel **must match this version and the ROM's kernel commit.**

## 1. Pick a matching kernel

Use a prebuilt that matches the device **and** the running kernel commit. Source used: **`hot-YUser/OP13_AOSP_KernelSU_SUSFS`** (built from `LineageOS/android_kernel_oneplus_sm8750`).

- Match `uname -r` to the release's kernel line (e.g. `6.6.144`), and confirm the release's build commit equals the `-g<commit>` in `uname -r`.
- Pick the **KernelSU-Next** variant to match this device's root (`AK3-OP13-lineage-24.0-<kver>-KernelSU-Next_<code>-SUSFS_<ver>.zip`).
- These ship an **AnyKernel3 zip** (no boot.img); it replaces only the `boot` partition and leaves `init_boot` stock.

A patched **init_boot** image (KSU-Next LKM) does **not** contain SUSFS — SUSFS is a kernel patch and lives in **boot.img**.

## 2. Back up first (non-negotiable)

```powershell
adb shell su -c "dd if=/dev/block/by-name/boot_$(getprop ro.boot.slot_suffix | tr -d _) of=/data/local/tmp/boot-backup.img"
```

Pull both `boot_<slot>` and `init_boot_<slot>` to the PC and record their sha256. Also keep the **stock** `init_boot.img` of the current LineageOS build (verify it contains no `kernelsu.ko`).

## 3. Build the flashable boot.img

Repack the current boot with the new kernel `Image` (what AnyKernel3 does, but reviewable up front):

```powershell
unzip -o AK3-OP13-*.zip Image
adb shell su -c "cd /data/local/tmp && magiskboot unpack boot-backup.img && cp /path/Image kernel && magiskboot repack boot-backup.img boot_susfs.img"
```

Verify the repacked kernel banner is the new `6.6.144-4k` and contains `susfs` strings before flashing.

## 4. Flash (both partitions, one session)

Flash the SUSFS boot **and** restore stock init_boot together, so the new built-in-KSU kernel never boots against the old LKM init_boot:

```powershell
adb reboot bootloader
```

```powershell
fastboot flash boot_<slot> boot_susfs.img
```

```powershell
fastboot flash init_boot_<slot> init_boot_stock.img
```

```powershell
fastboot reboot
```

No `vbmeta` / `--disable-verity` step is needed here (verity is already off).

## 5. Fix the manager version (the gotcha)

After boot, KSU grants root but **modules may not mount** (no Zygisk, no daemons) if the **manager app version is older than the kernel's API**. The KSU-Next manager screen shows e.g. _"manager version 5 is too low… upgrade to 7 or higher."_

Install a manager whose API matches the kernel (same build line, e.g. build `3376x`, API 7) over the old one, then reboot:

```powershell
adb install -r KernelSU_Next_<matching-version>.apk
```

```powershell
adb reboot
```

Confirm on the manager: **Working / BUILT-IN**, manager and kernel both the same API, `Modules` non-zero, Zygisk enabled, **SuSFS Supported**.

## 6. Configure SUSFS (separate step)

The kernel only _supports_ SUSFS; nothing is hidden until configured.

- Per-app `umount_modules` (via the manager or `ksud profile`) uses `try_umount`, but a detector that reads mounts from an **isolated zygote process** bypasses it.
- Whole-uid hiding needs `sus_mount` / `sus_path`, which require the **`ksu_susfs` binary** from the **susfs4ksu module** (`sidex15/susfs4ksu-module`). Match the module to the kernel's SUSFS version (a nightly build may be needed for the newest SUSFS); a bad SUSFS config at boot can **bootloop**.

## 7. Rollback

From the bootloader, restore the saved partitions:

```powershell
fastboot flash boot_<slot> boot-backup.img
```

```powershell
fastboot flash init_boot_<slot> init_boot-patched-backup.img
```

## Caveats

- **Every LineageOS OTA overwrites boot + init_boot** (and may reset vbmeta on the other slot). After each update, get a SUSFS kernel built for the new kernel commit and reflash.
- A custom kernel's generic version string (`build-user@build-host`) is a new detector signal ("modified boot context"); masking it needs SUSFS **uname/bootconfig spoofing**.
- Keep slot `_b` as the known-good slot; if boots fail, roll back on `_b` rather than letting it fall back to the stale `_a`.
