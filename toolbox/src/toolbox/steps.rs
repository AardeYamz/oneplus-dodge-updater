//! One function per step id in ui/renderer.js: the manual flash flow from docs/update-flow.md.
use crate::parse;
use crate::toolbox::fetch::free_space;
use crate::toolbox::proc::must;
use crate::toolbox::Toolbox;
use crate::util::{err, file_name, lock, path_str, size_is, R};
use serde_json::{json, Value};
use std::{fs, path::Path};

/// recovery.img is a fixed-size partition image; a short one means a bad download or a bad OrangeFox zip.
const RECOVERY_SIZE: u64 = 104_857_600;

/// Room kept free besides the ROM and images, so a write does not fill the volume to the last byte.
const SPACE_MARGIN: u64 = 256 * 1024 * 1024;

fn human(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else {
        format!("{} MB", n.div_ceil(1_000_000))
    }
}

/// `None` when `free` covers the part of `need` that is not on disk yet, plus the spare. Pure, so it has tests.
fn space_problem(dir: &Path, need: u64, present: u64, free: u64) -> Option<String> {
    let missing = need.saturating_sub(present).saturating_add(SPACE_MARGIN);
    (free < missing).then(|| {
        format!(
            "Not enough room in {}: {} free, {} needed for the ROM and images (including a 256 MB spare). Free some space, or set dataRoot to another drive.",
            dir.display(),
            human(free),
            human(missing)
        )
    })
}

impl Toolbox {
    pub(crate) fn status(&self) -> Value {
        let state = self.device_state();
        let mut info = json!({ "state": state });
        if state == "device" {
            info["version"] = self.prop("ro.lineage.version").into();
            info["kernel"] = self.adb(&["shell", "uname", "-r"], true).out.trim().into();
            info["slot"] = self.prop("ro.boot.slot_suffix").into();
        }
        let v = self.adb(&["--version"], true);
        info["adbVersion"] = parse::adb_version(&v.out).unwrap_or_else(|| "adb not found".into()).into();
        if let Some(step) = self.interrupted_step() {
            info["lastStep"] = step.into();
        }
        info
    }

    pub(crate) fn pick_build(&self, build: &str, file: &str) -> R<Value> {
        let t = self.latest(build, file)?;
        let current = if self.device_state() == "device" { self.prop("ro.lineage.version") } else { String::new() };
        let major = t["major"].as_str().unwrap_or_default();
        let major_change = !current.is_empty() && !current.starts_with(&format!("{major}."));
        Ok(json!({ "filename": t["filename"], "size": t["size"], "current": current, "majorChange": major_change }))
    }

    /// What would stop a later step: a tool that does not run, or a zip the flow needs but cannot find.
    /// These are reported at the start of the long download; they do not block it, because the download needs none of them.
    fn preflight(&self) -> Vec<String> {
        let mut bad = Vec::new();
        let dir = self.s("platformTools");
        for tool in ["adb", "fastboot"] {
            if self.run(&self.tool(tool), &["--version"], true).code != Some(0) {
                bad.push(format!("{tool} does not run (platformTools: {dir})."));
            }
        }
        for (key, label) in [("gapps", "GApps zip"), ("foxZip", "OrangeFox zip")] {
            let path = self.abs(&self.s(key));
            if !path.is_file() {
                bad.push(format!("{label} not found: {}", path.display()));
            }
        }
        bad
    }

    /// Refuse to start when the data folder cannot hold the ROM plus images. Files already on disk count as held, so
    /// a finished download passes and only the missing part plus `SPACE_MARGIN` is asked for. There is no free-space
    /// call on Linux, so the check is skipped there; before a build is picked it asks for the spare only.
    fn require_space(&self) -> R<()> {
        let picked = lock(&self.target).as_ref().map(|t| (t.release.clone(), t.dir.clone(), t.zip.clone(), t.local_zip));
        let mut files = Vec::new();
        if let Some((release, dir, zip, local_zip)) = picked {
            if !local_zip {
                files.push((zip, release.rom.size));
            }
            files.extend(release.images.iter().map(|i| (dir.join(&i.filename), i.size)));
        }
        let need: u64 = files.iter().map(|(_, size)| *size).sum();
        let present: u64 = files.iter().filter_map(|(p, _)| fs::metadata(p).ok()).map(|m| m.len()).sum();
        let folder = self.artifact(&[]);
        fs::create_dir_all(&folder).map_err(err)?;
        let Some(free) = free_space(&folder) else { return Ok(()) };
        if let Some(problem) = space_problem(&folder, need, present, free) {
            return Err(problem);
        }
        self.log(&format!("Disk: {} free, {} still needed.", human(free), human(need.saturating_sub(present))), "info");
        Ok(())
    }

    pub(crate) fn step_download(&self) -> R<&'static str> {
        let (release, dir, zip, local_zip) = self.need_target(|t| (t.release.clone(), t.dir.clone(), t.zip.clone(), t.local_zip))?;
        for problem in self.preflight() {
            self.log(&format!("Preflight: {problem}"), "err");
        }
        self.require_space()?;
        fs::create_dir_all(&dir).map_err(err)?;
        if local_zip {
            self.log(&format!("Checking {}...", zip.display()), "info");
            if self.sha256(&zip)? != release.rom.sha256 {
                return Err(format!("{} does not match the published SHA-256.", zip.display()));
            }
            self.log(&format!("{} SHA-256 OK", release.rom.filename), "ok");
        } else {
            if let Some(parent) = zip.parent() {
                fs::create_dir_all(parent).map_err(err)?;
            }
            self.download(&release.rom, &zip)?;
        }
        for img in &release.images {
            self.download(img, &dir.join(&img.filename))?;
        }
        if !size_is(&dir.join("recovery.img"), RECOVERY_SIZE) {
            return Err("recovery.img size is wrong.".into());
        }
        Ok("Downloaded and verified.")
    }

    pub(crate) fn extract_fox(&self) -> R<&'static str> {
        self.require_space()?;
        let zip = self.abs(&self.s("foxZip"));
        if !zip.exists() {
            return Err(format!("Missing {}", zip.display()));
        }
        let dest = self.artifact(&["fox-extract"]);
        self.log(&format!("> extract {} -> {}", zip.display(), dest.display()), "cmd");
        crate::toolbox::fetch::unzip(&zip, &dest, || self.check_cancel())?;
        if !size_is(&dest.join("recovery.img"), RECOVERY_SIZE) {
            return Err("OrangeFox recovery.img is truncated. Do not flash it.".into());
        }
        Ok("OrangeFox recovery.img ready (104857600 bytes).")
    }

    pub(crate) fn flash_lineage_recovery(&self) -> R<&'static str> {
        self.require_space()?;
        let img = self.verified_image("recovery.img")?;
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "recovery", &path_str(&img)], false))?;
        must(self.fastboot(&["reboot", "recovery"], false))?;
        Ok("On the phone: Apply update -> Apply from ADB, then run the next step.")
    }

    pub(crate) fn sideload_rom(&self) -> R<&'static str> {
        self.require_space()?;
        let zip = self.need_target(|t| t.zip.clone())?;
        self.wait_for("sideload", 180)?;
        self.sideload(&zip)?;
        Ok("Wait for the phone to say it finished. Then on the phone: Advanced -> Reboot to recovery, then Apply update -> Apply from ADB.")
    }

    pub(crate) fn sideload_gapps(&self) -> R<&'static str> {
        self.require_space()?;
        let zip = self.abs(&self.s("gapps"));
        if !zip.exists() {
            return Err(format!("Missing {}", zip.display()));
        }
        self.wait_for("sideload", 180)?;
        self.sideload(&zip)?;
        Ok("Answer Yes to the signature warning. Then tap Reboot system now.")
    }

    /// Stopping near 47% is normal and can exit non-zero, so the output decides (see `parse::sideload_ok`).
    fn sideload(&self, zip: &std::path::Path) -> R<()> {
        let r = self.adb(&["sideload", &path_str(zip)], false);
        self.check_cancel()?;
        if parse::sideload_ok(&r.out) {
            return Ok(());
        }
        Err(format!("Sideload of {} did not finish. Check the phone and the log, then run this step again.", file_name(zip)))
    }

    pub(crate) fn flash_fox(&self) -> R<&'static str> {
        self.require_space()?;
        let img = self.artifact(&["fox-extract", "recovery.img"]);
        if !size_is(&img, RECOVERY_SIZE) {
            return Err(r#"Run "Extract OrangeFox" first."#.into());
        }
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "recovery", &path_str(&img)], false))?;
        must(self.fastboot(&["reboot"], false))?;
        self.wait_boot()?;
        Ok("OrangeFox flashed and the phone booted.")
    }

    pub(crate) fn push_init_boot(&self) -> R<String> {
        self.require_space()?;
        let img = self.verified_image("init_boot.img")?;
        let date = self.need_target(|t| t.date.clone())?;
        // Phone clock before the push: the patched image must be written after this.
        let now: u64 = must(self.adb(&["shell", "date", "+%s"], true))?.trim().parse().map_err(|_| "Could not read the phone's clock.")?;
        must(self.adb(&["push", &path_str(&img), &format!("/sdcard/Download/init_boot_{date}.img")], false))?;
        if let Some(t) = lock(&self.target).as_mut() {
            t.pushed_at = Some(now);
        }
        let kernel = self.adb(&["shell", "uname", "-r"], true).out.trim().to_string();
        Ok(format!(
            "Kernel {kernel}. In KernelSU-Next: Install -> Select and patch a file -> init_boot_{date}.img, and set the KMI to {} by hand.",
            self.s("kmi")
        ))
    }

    pub(crate) fn pull_and_flash_ksu(&self) -> R<&'static str> {
        self.require_space()?;
        let (date, pushed_at) = self.need_target(|t| (t.date.clone(), t.pushed_at))?;
        let pushed_at = pushed_at.ok_or("Run \"Push init_boot\" first: the patched image must be newer than that push.")?;
        // `stat` fails when the glob matches nothing; an empty listing is reported by newest_patched.
        let ls = self.adb(&["shell", "stat -c '%Y %n' /sdcard/Download/kernelsu_next_patched_*.img 2>/dev/null"], true).out;
        let remote = parse::newest_patched(&ls, pushed_at)?;
        let out = self.artifact(&["images", &format!("ksu-patched-init_boot-{date}.img")]);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(err)?;
        }
        must(self.adb(&["pull", &remote, &path_str(&out)], false))?;
        let ver = parse::vermagic(&fs::read(&out).map_err(err)?).unwrap_or_else(|| "vermagic not found".into());
        self.log(&ver, "info");
        let kmi = self.s("kmi");
        let want = kmi.split('-').nth(1).unwrap_or_default(); // android15-6.6 -> 6.6
        if !ver.starts_with(&format!("vermagic={want}.")) {
            return Err(format!("Wrong KMI in the patched image ({ver}). Re-patch with {kmi}."));
        }
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "init_boot", &path_str(&out)], false))?;
        must(self.fastboot(&["reboot"], false))?;
        self.wait_boot()?;
        Ok("Root flashed. Open the KernelSU-Next manager and confirm it says Working.")
    }

    pub(crate) fn rollback_root(&self) -> R<&'static str> {
        self.require_space()?;
        let img = self.verified_image("init_boot.img")?;
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "init_boot", &path_str(&img)], false))?;
        must(self.fastboot(&["reboot"], false))?;
        Ok("Stock init_boot restored.")
    }

    pub(crate) fn reboot(&self, to: &str) -> R<String> {
        let args: Vec<&str> = if to == "system" { vec!["reboot"] } else { vec!["reboot", to] };
        if self.device_state() == "fastboot" { must(self.fastboot(&args, false))? } else { must(self.adb(&args, false))? };
        Ok(format!("Rebooting to {to}."))
    }

    /// One-off adb/fastboot command, limited to the commands `parse::check_custom` allows.
    pub(crate) fn custom(&self, line: &str) -> R<&'static str> {
        let parts = parse::split_line(line);
        let Some((cmd, args)) = parts.split_first().filter(|(c, _)| *c == "adb" || *c == "fastboot") else {
            return Err("Only adb and fastboot commands are allowed here.".into());
        };
        if parse::check_custom(cmd, args)? {
            self.guard_device()?;
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = self.run(&self.tool(cmd), &args, false);
        self.check_cancel()?;
        // `adb sideload` is judged by its output, like the sideload steps.
        if args.first() == Some(&"sideload") && parse::sideload_ok(&r.out) {
            return Ok("Done.");
        }
        must(r)?;
        Ok("Done.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_check_counts_files_already_on_disk() {
        let dir = Path::new(r"C:\data\artifacts");
        let gb = 1_000_000_000;
        // Nothing downloaded yet: the whole ROM plus images must fit.
        assert!(space_problem(dir, 8 * gb, 0, 2 * gb).unwrap().starts_with("Not enough room"));
        assert!(space_problem(dir, 8 * gb, 0, 9 * gb).is_none());
        // Everything is on disk: only the spare is asked for.
        assert!(space_problem(dir, 8 * gb, 8 * gb, 300 * 1024 * 1024).is_none());
        assert!(space_problem(dir, 8 * gb, 8 * gb, 10 * 1024 * 1024).is_some());
        // Half is on disk: the missing half plus the spare is asked for.
        assert!(space_problem(dir, 8 * gb, 7 * gb, 1_300_000_000).is_none());
        assert!(space_problem(dir, 8 * gb, 7 * gb, 1_200_000_000).is_some());
    }

    #[test]
    fn sizes_read_as_gb_and_mb() {
        assert_eq!(human(6_900_000_000), "6.9 GB");
        assert_eq!(human(12_000_000), "12 MB");
        assert_eq!(human(1), "1 MB");
    }
}
