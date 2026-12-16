//! The susfs path: swap in a KernelSU-Next + SUSFS boot.img, verify it first, back up and roll back. Separate from the
//! linear "Manual flash" steps because susfs replaces boot (not init_boot/LKM) and is re-applied after every OTA.
//! Mirrors docs/susfs-flash-guide.md. One function per susfs step id in ui/renderer.js.
use crate::parse;
use crate::toolbox::proc::must;
use crate::toolbox::Toolbox;
use crate::util::{err, file_name, path_str, R};
use serde_json::{json, Value};
use std::fs;

impl Toolbox {
    /// `_a` / `_b` for the active slot: from ro.boot.slot_suffix when booted, or `current-slot` in the bootloader.
    fn slot_suffix(&self) -> R<String> {
        if self.device_state() == "fastboot" {
            let out = self.fastboot(&["getvar", "current-slot"], true).out;
            let s = parse::fastboot_var(&out, "current-slot").ok_or("Could not read current-slot from the bootloader.")?;
            return Ok(format!("_{s}"));
        }
        let s = self.prop("ro.boot.slot_suffix");
        if s.is_empty() {
            Err("Could not read ro.boot.slot_suffix from the phone.".into())
        } else {
            Ok(s)
        }
    }

    /// Run a command as root and return its trimmed stdout. The whole command is one single-quoted argument so adb sends
    /// it to `su -c` as one string (it must not contain a single quote); used only for the read-only checks below.
    fn su(&self, cmd: &str) -> String {
        self.adb(&["shell", &format!("su -c '{cmd}'")], true).out.trim().to_string()
    }

    /// The susfs boot.img chosen in Settings (a KernelSU-Next + SUSFS kernel for this build), as an absolute path.
    fn susfs_boot(&self) -> R<std::path::PathBuf> {
        let raw = self.s("susfsBoot");
        if raw.trim().is_empty() {
            return Err("Set \"SUSFS boot.img\" in Settings first (a KernelSU-Next + SUSFS boot image for this build).".into());
        }
        let p = self.abs(&raw);
        if !p.is_file() {
            return Err(format!("SUSFS boot.img not found: {}", p.display()));
        }
        Ok(p)
    }

    /// Pull the live boot and init_boot partitions to artifacts\susfs\backup\ so a susfs flash can be rolled back.
    /// Reads the raw partitions with root `dd`; the phone must be booted to system with root.
    pub(crate) fn backup_boot(&self) -> R<String> {
        self.require_space()?;
        self.guard_device()?;
        if self.device_state() != "device" {
            return Err("Boot the phone to system (rooted) first: the backup reads the live boot partitions.".into());
        }
        let slot = self.slot_suffix()?;
        let dir = self.artifact(&["susfs", "backup"]);
        fs::create_dir_all(&dir).map_err(err)?;
        let mut done = Vec::new();
        for part in ["boot", "init_boot"] {
            let dev = format!("/dev/block/by-name/{part}{slot}");
            let remote = format!("/sdcard/Download/{part}{slot}-backup.img");
            must(self.adb(&["shell", &format!("su -c 'dd if={dev} of={remote}'")], false))
                .map_err(|e| format!("Could not read {dev} (need root): {e}"))?;
            let out = dir.join(format!("{part}{slot}.img"));
            must(self.adb(&["pull", &remote, &path_str(&out)], false))?;
            let _ = self.adb(&["shell", &format!("su -c 'rm -f {remote}'")], true);
            let sha = self.sha256(&out)?;
            self.log(&format!("Backed up {part}{slot} -> {} (sha256 {}…)", file_name(&out), &sha[..16]), "ok");
            done.push(format!("{part}{slot}.img"));
        }
        Ok(format!("Backed up {} to {}.", done.join(" + "), dir.display()))
    }

    /// Flash the chosen SUSFS boot.img to the active boot slot and restore this build's stock init_boot alongside it
    /// (the susfs kernel has KernelSU built in, so the LKM-patched init_boot must go). Verifies the image carries a
    /// susfs kernel of the right KMI before touching the phone, and refuses unless a backup exists.
    pub(crate) fn flash_susfs(&self) -> R<&'static str> {
        self.require_space()?;
        let boot = self.susfs_boot()?;
        let data = fs::read(&boot).map_err(err)?;
        if !parse::has_susfs(&data) {
            return Err(format!("{} has no susfs marker — refusing to flash (is this really a SUSFS kernel?).", file_name(&boot)));
        }
        let ver = parse::vermagic(&data);
        let kmi = self.s("kmi");
        let want = kmi.split('-').nth(1).unwrap_or_default(); // android15-6.6 -> 6.6
        if let Some(v) = &ver {
            self.log(v, "info");
            if !want.is_empty() && !v.starts_with(&format!("vermagic={want}.")) {
                return Err(format!("{} is the wrong KMI ({v}); expected {want}.x for {kmi}.", file_name(&boot)));
            }
        } else {
            self.log(&format!("No vermagic found in {} (kernel still carries the susfs marker).", file_name(&boot)), "info");
        }
        // Stock init_boot for the picked build, to undo any LKM patch.
        let init = self.verified_image("init_boot.img")?;
        let slot = self.slot_suffix()?;
        let backup = self.artifact(&["susfs", "backup", &format!("boot{slot}.img")]);
        if !backup.is_file() {
            return Err(format!("No boot backup at {}. Run \"Back up boot\" before flashing SUSFS.", backup.display()));
        }
        self.to_bootloader()?;
        must(self.fastboot(&["flash", &format!("boot{slot}"), &path_str(&boot)], false))?;
        must(self.fastboot(&["flash", &format!("init_boot{slot}"), &path_str(&init)], false))?;
        must(self.fastboot(&["reboot"], false))?;
        self.wait_boot()?;
        Ok("SUSFS kernel flashed and the phone booted. If modules do not mount, run \"Check SUSFS\": the KSU-Next manager app may need upgrading to the kernel's API.")
    }

    /// Restore the boot + init_boot saved by `backup_boot`, undoing a susfs flash.
    pub(crate) fn rollback_susfs(&self) -> R<&'static str> {
        self.require_space()?;
        let slot = self.slot_suffix()?;
        let dir = self.artifact(&["susfs", "backup"]);
        let boot = dir.join(format!("boot{slot}.img"));
        let init = dir.join(format!("init_boot{slot}.img"));
        if !boot.is_file() || !init.is_file() {
            return Err(format!("No backup for slot {slot} in {}. Nothing to roll back to.", dir.display()));
        }
        self.to_bootloader()?;
        must(self.fastboot(&["flash", &format!("boot{slot}"), &path_str(&boot)], false))?;
        must(self.fastboot(&["flash", &format!("init_boot{slot}"), &path_str(&init)], false))?;
        must(self.fastboot(&["reboot"], false))?;
        self.wait_boot()?;
        Ok("Restored the backed-up boot + init_boot.")
    }

    /// Read-only health check: susfs state, kernel, the KSU-Next manager's version, and whether modules are mounted.
    /// Flags the two traps from the guide — susfs gone after an OTA, and a manager older than the kernel's API.
    pub(crate) fn susfs_check(&self) -> R<Value> {
        if self.device_state() != "device" {
            return Err("Boot the phone to system first: the check reads the running kernel.".into());
        }
        let kernel = self.adb(&["shell", "uname", "-r"], true).out.trim().to_string();
        let support = self.su("/data/adb/ksud susfs support");
        let version = self.su("/data/adb/ksud susfs version");
        let features = self.su("/data/adb/ksud susfs features");
        let supported = parse::susfs_supported(&support, &version);
        let mgr = self.adb(&["shell", "dumpsys", "package", "com.rifsxd.ksunext"], true).out;
        let manager = parse::pkg_version_code(&mgr);
        let dirs = parse::module_dirs(&self.su("ls -1 /data/adb/modules 2>/dev/null"));
        let mounted: usize = self.su("grep -c -e /data/adb/modules /proc/self/mountinfo").trim().parse().unwrap_or(0);

        let mut warnings = Vec::new();
        if !supported {
            warnings.push("susfs is not active. If it was before, an OTA has overwritten boot — run \"Flash SUSFS boot\" again.".to_string());
        }
        if manager.is_none() {
            warnings.push("KernelSU-Next manager app not found (com.rifsxd.ksunext).".to_string());
        }
        if supported && dirs > 0 && mounted == 0 {
            warnings.push(format!(
                "{dirs} module(s) installed but none are mounted — the KSU-Next manager app is likely older than the kernel's API. Upgrade the manager, then reboot."
            ));
        }
        for w in &warnings {
            self.log(w, "err");
        }
        if warnings.is_empty() {
            self.log("SUSFS check: nothing to flag.", "ok");
        }
        Ok(json!({
            "kernel": kernel,
            "susfs": { "supported": supported, "version": version, "support": support, "features": features },
            "manager": manager,
            "modules": { "installed": dirs, "mounted": mounted },
            "warnings": warnings,
        }))
    }
}
