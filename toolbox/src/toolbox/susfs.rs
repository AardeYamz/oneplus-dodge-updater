//! The susfs path: swap in a KernelSU-Next + SUSFS boot.img, verify it first, back up and roll back. Separate from the
//! linear "Manual flash" steps because susfs replaces boot (not init_boot/LKM) and is re-applied after every OTA.
//! Mirrors docs/susfs-flash-guide.md. One function per susfs step id in ui/renderer.js.
use crate::parse::{self, RemoteFile};
use crate::toolbox::proc::must;
use crate::toolbox::Toolbox;
use crate::util::{err, file_name, path_str, R};
use serde_json::{json, Map, Value};
use std::{fs, io::Read, path::Path};

/// Prebuilt KernelSU-Next + SUSFS kernels for LineageOS on dodge, one release per kernel commit.
const RELEASES: &str = "https://api.github.com/repos/hot-YUser/OP13_AOSP_KernelSU_SUSFS/releases?per_page=30";
/// Scratch folder on the phone for the repack.
const WORK: &str = "/data/local/tmp/dodge-susfs";
const MAGISKBOOT: &str = "/data/adb/ksu/bin/magiskboot";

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
            let new = dir.join(format!("{part}{slot}.img.new"));
            must(self.adb(&["pull", &remote, &path_str(&new)], false))?;
            let _ = self.adb(&["shell", &format!("su -c 'rm -f {remote}'")], true);
            // boot comes first, so refusing here also leaves the init_boot backup alone.
            if part == "boot" && out.is_file() && parse::has_susfs(&fs::read(&new).map_err(err)?) {
                let _ = fs::remove_file(&new);
                return Err(format!(
                    "The phone already runs a SUSFS kernel: keeping the existing backup in {}. Roll back first to take a new one.",
                    dir.display()
                ));
            }
            fs::rename(&new, &out).map_err(err)?;
            let sha = self.sha256(&out)?;
            self.log(&format!("Backed up {part}{slot} -> {} (sha256 {}…)", file_name(&out), &sha[..16]), "ok");
            done.push(format!("{part}{slot}.img"));
        }
        Ok(format!("Backed up {} to {}.", done.join(" + "), dir.display()))
    }

    /// Download the SUSFS kernel matching the running kernel commit, repack it into the backed-up boot.img with the
    /// phone's magiskboot, and point the "SUSFS boot.img" setting at the result. Nothing is flashed.
    pub(crate) fn build_susfs(&self) -> R<String> {
        self.require_space()?;
        self.guard_device()?;
        if self.device_state() != "device" {
            return Err("Boot the phone to system (rooted) first: the build reads its kernel version and runs magiskboot.".into());
        }
        let uname = self.adb(&["shell", "uname", "-r"], true).out;
        let (version, commit) = parse::kernel_release(&uname)
            .ok_or_else(|| format!("Could not read the kernel version and commit from uname -r: '{}'", uname.trim()))?;
        let slot = self.slot_suffix()?;
        let backup = self.artifact(&["susfs", "backup", &format!("boot{slot}.img")]);
        if !backup.is_file() {
            return Err(format!("No boot backup at {}. Run \"Back up boot\" first.", backup.display()));
        }
        if parse::linux_version(&fs::read(&backup).map_err(err)?).is_some_and(|v| v != version) {
            return Err(format!("The boot backup is not kernel {version} (from before an update?). Run \"Back up boot\" again."));
        }

        let releases: Value = serde_json::from_reader(
            self.http.get(RELEASES).header("User-Agent", "dodge-toolbox").call().map_err(err)?.into_body().into_reader(),
        )
        .map_err(err)?;
        let file: RemoteFile = parse::pick_susfs_release(&releases, &version, &commit)?;
        let dir = self.artifact(&["susfs"]);
        fs::create_dir_all(&dir).map_err(err)?;
        let zip = dir.join(&file.filename);
        self.download(&file, &zip)?;
        let image = dir.join("Image");
        extract_image(&zip, &image)?;
        self.check_susfs_kernel(&fs::read(&image).map_err(err)?, &version, &file.filename)?;

        let out = dir.join("boot_susfs.img");
        let new = dir.join("boot_susfs.img.new");
        let _ = fs::remove_file(&new);
        let root = |cmd: String| must(self.adb(&["shell", &format!("su -c '{cmd}'")], false));
        must(self.adb(&["shell", &format!("mkdir -p {WORK}")], false))?;
        let built = (|| -> R<()> {
            must(self.adb(&["push", &path_str(&backup), &format!("{WORK}/boot.img")], false))?;
            must(self.adb(&["push", &path_str(&image), &format!("{WORK}/Image")], false))?;
            root(format!(
                "cd {WORK} && {MAGISKBOOT} unpack boot.img && cp Image kernel && {MAGISKBOOT} repack boot.img boot_susfs.img && chmod 644 boot_susfs.img"
            ))?;
            must(self.adb(&["pull", &format!("{WORK}/boot_susfs.img"), &path_str(&new)], false))?;
            Ok(())
        })();
        let _ = root(format!("rm -rf {WORK}"));
        let _ = fs::remove_file(&image);
        built?;
        if self.dry_run() {
            return Ok("Dry run: nothing was repacked.".into());
        }
        self.check_susfs_kernel(&fs::read(&new).map_err(err)?, &version, "The repacked boot.img")?;
        fs::rename(&new, &out).map_err(err)?;
        let mut set = Map::new();
        set.insert("susfsBoot".into(), path_str(&out).into());
        self.set_settings(set);
        Ok(format!("Built {} from {} and set it as the SUSFS boot.img.", out.display(), file.filename))
    }

    /// Refuse anything that is not a SUSFS kernel of `version` (e.g. 6.6.164).
    fn check_susfs_kernel(&self, data: &[u8], version: &str, name: &str) -> R<()> {
        if !parse::has_susfs(data) {
            return Err(format!("{name} has no susfs marker (is this really a SUSFS kernel?)."));
        }
        match parse::linux_version(data) {
            Some(v) if v == version => Ok(()),
            v => Err(format!("{name} is kernel {}, but {version} is needed.", v.as_deref().unwrap_or("unknown"))),
        }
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
        // An image built before an OTA still has the susfs marker and KMI, but not the running kernel's version.
        if self.device_state() == "device" {
            let uname = self.adb(&["shell", "uname", "-r"], true).out;
            if let (Some((running, _)), Some(image)) = (parse::kernel_release(&uname), parse::linux_version(&data)) {
                if running != image {
                    return Err(format!(
                        "{} is kernel {image}, but the phone runs {running}. Run \"Build SUSFS boot.img\" again.",
                        file_name(&boot)
                    ));
                }
            }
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

/// Write the `Image` entry of an AnyKernel3 zip to `out`.
fn extract_image(zip: &Path, out: &Path) -> R<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(zip).map_err(err)?).map_err(err)?;
    let mut data = Vec::new();
    archive.by_name("Image").map_err(|e| format!("No kernel Image in {}: {e}", file_name(zip)))?.read_to_end(&mut data).map_err(err)?;
    fs::write(out, data).map_err(err)
}
