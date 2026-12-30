//! One function per step id in ui/renderer.js: the manual flash flow from docs/update-flow.md.
use crate::parse;
use crate::toolbox::fetch::free_space;
use crate::toolbox::proc::must;
use crate::toolbox::settings::{DEFAULT_DEVICE, DEFAULT_FOX_ZIP};
use crate::toolbox::Toolbox;
use crate::util::{err, file_name, lock, path_str, size_is, R};
use serde_json::{json, Value};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// Room kept free besides the ROM and images, so a write does not fill the volume to the last byte.
const SPACE_MARGIN: u64 = 256 * 1024 * 1024;

fn human(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else {
        format!("{} MB", n.div_ceil(1_000_000))
    }
}

/// The yyyyMMdd date in a downloaded build's name: a ROM zip, a `builds\\<major>-<date>` folder or a patched image.
fn name_date(name: &str, pattern: &str, device: &str) -> Option<String> {
    if let Some((_, date)) = parse::rom_version(pattern, name, device) {
        return Some(date);
    }
    let stem = name.strip_suffix(".img").unwrap_or(name);
    let last = stem.rsplit('-').next()?;
    (last.len() == 8 && last.bytes().all(|b| b.is_ascii_digit())).then(|| last.to_string())
}

/// True when a build dated `date` stays: both bounds are yyyyMMdd and either may be empty (open).
fn keep_date(date: &str, from: &str, to: &str) -> bool {
    (from.is_empty() || date >= from) && (to.is_empty() || date <= to)
}

/// A date input (yyyy-mm-dd) as yyyyMMdd; an empty input stays empty.
fn date_bound(value: &str, label: &str) -> R<String> {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    if value.trim().is_empty() {
        Ok(String::new())
    } else if digits.len() == 8 {
        Ok(digits)
    } else {
        Err(format!("{label} must be a date like 2026-12-01."))
    }
}

/// Write the `lib/<abi>/libksud.so` entry of the manager APK to `out`.
fn extract_ksud(apk: &Path, abi: &str, out: &Path) -> R<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(apk).map_err(err)?).map_err(err)?;
    let names: Vec<String> = archive.file_names().filter_map(Result::ok).map(|n| n.into_owned()).collect();
    let entry = parse::ksud_entry(&names, abi)
        .ok_or_else(|| format!("No lib/{abi}/libksud.so in {} (not a KernelSU-Next manager APK?).", file_name(apk)))?;
    let mut data = Vec::new();
    archive.by_name(&entry).map_err(err)?.read_to_end(&mut data).map_err(err)?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(err)?;
    }
    fs::write(out, data).map_err(err)
}

/// One downloaded build file or folder, with the date in its name.
struct PruneItem {
    path: PathBuf,
    date: String,
    size: u64,
}

/// The entries of `dir`; a missing folder or an unreadable entry just gives fewer of them.
fn entries(dir: &Path) -> Vec<fs::DirEntry> {
    fs::read_dir(dir).map(|d| d.flatten().collect()).unwrap_or_default()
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

/// The page sends the target as text, so only known ones reach adb or fastboot.
fn check_reboot_target(to: &str) -> R<()> {
    if matches!(to, "system" | "bootloader" | "recovery" | "sideload" | "sideload-auto-reboot") {
        return Ok(());
    }
    Err(format!("'{to}' is not a reboot target."))
}

impl Toolbox {
    pub(crate) fn status(&self) -> Value {
        let state = self.device_state();
        let mut info = json!({ "state": state });
        if state == "device" {
            info["version"] = self.prop(&self.version_prop()).into();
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
        let current = if self.device_state() == "device" { self.prop(&self.version_prop()) } else { String::new() };
        let filename = t["filename"].as_str().unwrap_or_default();
        let version = t["version"].as_str().unwrap_or_default();
        let date = t["date"].as_str().unwrap_or_default();
        let major_change = !current.is_empty() && !parse::major_matches(&current, version);
        // The phone already runs this build: the UI must not carry on into the flash steps (update-lineage.ps1 stops too).
        let already_installed = parse::already_installed(&current, version, date);
        Ok(json!({
            "filename": filename, "size": t["size"], "current": current,
            "majorChange": major_change, "alreadyInstalled": already_installed
        }))
    }

    /// What would stop a later step: a tool that does not run, or a zip the flow needs but cannot find.
    /// These are reported at the start of the long download; they do not block it, because the download needs none of them.
    fn preflight(&self) -> Vec<String> {
        let mut bad = Vec::new();
        let dir = self.s("platformTools");
        for tool in ["adb", "fastboot"] {
            match self.tool(tool) {
                Ok(exe) if self.run(&exe, &["--version"], true).code == Some(0) => {}
                Ok(_) => bad.push(format!("{tool} does not run (platformTools: {dir}).")),
                Err(e) => bad.push(e),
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
    pub(crate) fn require_space(&self) -> R<()> {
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
        let want = self.recovery_size()?;
        if want > 0 && !size_is(&dir.join("recovery.img"), want) {
            return Err(format!("recovery.img size is wrong (expected {want} bytes)."));
        }
        Ok("Downloaded and verified.")
    }

    /// The default OrangeFox zip is built for the dodge only: refuse it for any other codename.
    fn require_own_fox(&self) -> R<()> {
        let device = self.device();
        if device != DEFAULT_DEVICE && file_name(&self.abs(&self.s_or("foxZip", DEFAULT_FOX_ZIP))) == file_name(Path::new(DEFAULT_FOX_ZIP)) {
            return Err(format!("The default OrangeFox zip is for {DEFAULT_DEVICE}, not {device}. Set foxZip in Settings."));
        }
        Ok(())
    }

    pub(crate) fn extract_fox(&self) -> R<String> {
        self.require_own_fox()?;
        self.require_space()?;
        let zip = self.abs(&self.s("foxZip"));
        if !zip.exists() {
            return Err(format!("Missing {}", zip.display()));
        }
        let dest = self.artifact(&["fox-extract"]);
        self.log(&format!("> extract {} -> {}", zip.display(), dest.display()), "cmd");
        crate::toolbox::fetch::unzip(&zip, &dest, || self.check_cancel())?;
        let want = self.recovery_size()?;
        if want > 0 && !size_is(&dest.join("recovery.img"), want) {
            return Err("OrangeFox recovery.img is truncated. Do not flash it.".into());
        }
        Ok(if want > 0 {
            format!("OrangeFox recovery.img ready ({want} bytes).")
        } else {
            "OrangeFox recovery.img ready (size check off).".to_string()
        })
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
        self.require_own_fox()?;
        self.require_space()?;
        let img = self.artifact(&["fox-extract", "recovery.img"]);
        let want = self.recovery_size()?;
        if !img.is_file() || (want > 0 && !size_is(&img, want)) {
            return Err(r#"Run "Extract OrangeFox" first."#.into());
        }
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "recovery", &path_str(&img)], false))?;
        self.reboot_and_wait_boot()?;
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
            self.kmi()
        ))
    }

    /// Patch the pushed init_boot.img with the `ksud` binary from the KernelSU-Next manager APK. It runs as the adb
    /// shell user (no root) and writes the image to /sdcard/Download, so no manager UI taps are needed.
    pub(crate) fn patch_ksu(&self) -> R<String> {
        self.require_space()?;
        let (date, pushed_at) = self.need_target(|t| (t.date.clone(), t.pushed_at))?;
        if pushed_at.is_none() {
            return Err("Run \"Push init_boot\" first: the patch works on the pushed init_boot image.".into());
        }
        if !parse::valid_build_date(&date) {
            return Err("Pick a build first (step 1): its date names the pushed init_boot image.".into());
        }
        let kmi = self.kmi();
        if !parse::safe_token(&kmi) {
            return Err(format!("The kmi setting must be a plain token like android15-6.6, not '{kmi}'."));
        }
        let pattern = self.ksu_patched();
        if !parse::safe_glob(&pattern) {
            return Err(format!("The ksuPatched setting must be a plain file pattern (letters, digits, . _ - *), not '{pattern}'."));
        }
        let out_name = parse::patched_name(&pattern, &date);
        let remote_ksud = "/data/local/tmp/toolbox-ksud";
        let pushed_img = format!("/sdcard/Download/init_boot_{date}.img");
        let command = format!("{remote_ksud} boot-patch -b {pushed_img} --kmi {kmi} -o /sdcard/Download --out-name {out_name}");
        if self.dry_run() {
            self.adb(&["shell", &command], false);
            return Ok(format!("Dry run: would patch init_boot_{date}.img with ksud to /sdcard/Download/{out_name}."));
        }
        self.guard_device()?;
        if self.device_state() != "device" {
            return Err("Boot the phone to system first: the patch runs ksud on the phone over adb.".into());
        }
        let dir = self.artifact(&["kernelsu-next"]);
        fs::create_dir_all(&dir).map_err(err)?;
        let apk = {
            let configured = self.s("ksuApk");
            if !configured.trim().is_empty() {
                let p = self.abs(&configured);
                if !p.is_file() {
                    return Err(format!("KernelSU-Next manager APK not found: {}", p.display()));
                }
                p
            } else {
                let pkg = self.ksu_package();
                if !parse::safe_token(&pkg) {
                    return Err(format!("The ksuPackage setting is not a package name: '{pkg}'."));
                }
                let listed = self.adb(&["shell", "pm", "path", &pkg], true);
                let remote_apk = parse::apk_path(&listed.out).ok_or_else(|| {
                    format!("The KernelSU-Next manager ({pkg}) is not installed on the phone. Install it, or set \"KernelSU-Next manager APK\" in Settings.")
                })?;
                let local = dir.join("manager.apk");
                must(self.adb(&["pull", &remote_apk, &path_str(&local)], false))?;
                local
            }
        };
        let abi = self.prop("ro.product.cpu.abi");
        if !parse::safe_token(&abi) {
            return Err(format!("Could not read the phone's CPU ABI (got '{abi}')."));
        }
        let ksud = dir.join("ksud");
        extract_ksud(&apk, &abi, &ksud)?;
        self.log(&format!("ksud from {} (abi {abi}); KMI {kmi}.", file_name(&apk)), "info");
        must(self.adb(&["push", &path_str(&ksud), remote_ksud], false))?;
        must(self.adb(&["shell", "chmod", "755", remote_ksud], true))?;
        let r = self.adb(&["shell", &command], false);
        let _ = self.adb(&["shell", "rm", "-f", remote_ksud], true);
        self.check_cancel()?;
        let out = must(r)?;
        if !out.contains("Done!") {
            return Err("ksud did not report success. Check the log above, and patch init_boot in the manager if needed.".into());
        }
        Ok(format!("Patched with ksud ({kmi}) -> /sdcard/Download/{out_name}. Next: pull, check and flash."))
    }

    pub(crate) fn pull_and_flash_ksu(&self) -> R<&'static str> {
        self.require_space()?;
        let (date, pushed_at) = self.need_target(|t| (t.date.clone(), t.pushed_at))?;
        let pushed_at = pushed_at.ok_or("Run \"Push init_boot\" first: the patched image must be newer than that push.")?;
        let pattern = self.ksu_patched();
        if !parse::safe_glob(&pattern) {
            return Err(format!("The ksuPatched setting must be a plain file pattern (letters, digits, . _ - *), not '{pattern}'."));
        }
        // `stat` fails when the glob matches nothing; an empty listing is reported by newest_patched.
        let ls = self.adb(&["shell", &format!("stat -c '%Y %n' /sdcard/Download/{pattern} 2>/dev/null")], true).out;
        let remote = parse::newest_patched(&ls, pushed_at, &pattern)?;
        let out = self.artifact(&["images", &format!("ksu-patched-init_boot-{date}.img")]);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(err)?;
        }
        must(self.adb(&["pull", &remote, &path_str(&out)], false))?;
        let ver = parse::vermagic(&fs::read(&out).map_err(err)?).unwrap_or_else(|| "vermagic not found".into());
        self.log(&ver, "info");
        let kmi = self.kmi();
        let want = parse::kmi_version(&kmi); // android15-6.6 -> 6.6
        if !ver.starts_with(&format!("vermagic={want}.")) {
            return Err(format!("Wrong KMI in the patched image ({ver}). Re-patch with {kmi}."));
        }
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "init_boot", &path_str(&out)], false))?;
        self.reboot_and_wait_boot()?;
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
        check_reboot_target(to)?;
        let args: Vec<&str> = if to == "system" { vec!["reboot"] } else { vec!["reboot", to] };
        if self.device_state() == "fastboot" { must(self.fastboot(&args, false))? } else { must(self.adb(&args, false))? };
        Ok(format!("Rebooting to {to}."))
    }

    /// Every file and folder under artifacts\ that belongs to one build, oldest first.
    fn build_files(&self) -> Vec<PruneItem> {
        let mut items = Vec::new();
        let (pattern, device) = (self.rom_pattern(), self.device());
        for entry in entries(&self.artifact(&["lineage"])) {
            let Some(date) = name_date(&entry.file_name().to_string_lossy(), &pattern, &device) else { continue };
            let Ok(m) = entry.metadata() else { continue };
            if m.is_file() {
                items.push(PruneItem { path: entry.path(), date, size: m.len() });
            }
        }
        for entry in entries(&self.artifact(&["builds"])) {
            let Some(date) = name_date(&entry.file_name().to_string_lossy(), &pattern, &device) else { continue };
            let Ok(m) = entry.metadata() else { continue };
            if !m.is_dir() {
                continue;
            }
            let size = entries(&entry.path()).into_iter().filter_map(|f| f.metadata().ok()).map(|f| f.len()).sum();
            items.push(PruneItem { path: entry.path(), date, size });
        }
        for entry in entries(&self.artifact(&["images"])) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(date) = name.strip_prefix("ksu-patched-init_boot-").and_then(|n| name_date(n, &pattern, &device)) else { continue };
            let Ok(m) = entry.metadata() else { continue };
            if m.is_file() {
                items.push(PruneItem { path: entry.path(), date, size: m.len() });
            }
        }
        items.sort_by_key(|i| i.date.clone());
        items
    }

    /// What prune deletes: every build outside the range to keep, except the build picked in step 1.
    fn prune_plan(&self, from: &str, to: &str) -> R<Vec<PruneItem>> {
        let (from, to) = (date_bound(from, "Keep from")?, date_bound(to, "Keep to")?);
        if from.is_empty() && to.is_empty() {
            return Err("Choose a date range to keep: set Keep from, Keep to, or both.".into());
        }
        if !from.is_empty() && !to.is_empty() && from > to {
            return Err("Keep from is after Keep to.".into());
        }
        let picked = lock(&self.target).as_ref().map(|t| t.date.clone());
        Ok(self
            .build_files()
            .into_iter()
            .filter(|i| !keep_date(&i.date, &from, &to) && Some(&i.date) != picked.as_ref())
            .collect())
    }

    /// Lists what prune would delete, so the page can show it before anything goes.
    pub(crate) fn prune_scan(&self, from: &str, to: &str) -> R<Value> {
        let total = self.build_files().len();
        let remove = self.prune_plan(from, to)?;
        let bytes: u64 = remove.iter().map(|i| i.size).sum();
        let files: Vec<Value> = remove.iter().map(|i| json!({ "name": file_name(&i.path), "size": i.size })).collect();
        Ok(json!({ "count": files.len(), "bytes": bytes, "files": files, "kept": total.saturating_sub(files.len()) }))
    }

    /// Deletes what `prune_plan` lists. A file that cannot be removed is logged and the rest still go.
    pub(crate) fn prune_run(&self, from: &str, to: &str) -> R<Value> {
        let (mut deleted, mut bytes, mut failed) = (0u64, 0u64, 0u64);
        for item in self.prune_plan(from, to)? {
            self.check_cancel()?;
            let path = item.path;
            let r = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
            match r {
                Ok(()) => {
                    deleted += 1;
                    bytes += item.size;
                    self.log(&format!("Deleted {} ({})", file_name(&path), human(item.size)), "info");
                }
                Err(e) => {
                    failed += 1;
                    self.log(&format!("Could not delete {}: {e}", path.display()), "err");
                }
            }
        }
        Ok(json!({ "deleted": deleted, "bytes": bytes, "failed": failed }))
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
        let r = self.run(&self.tool(cmd)?, &args, false);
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
    fn only_known_reboot_targets_are_accepted() {
        assert!(check_reboot_target("recovery").is_ok());
        assert!(check_reboot_target("edl").is_err());
    }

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
    fn prune_reads_the_date_from_each_kind_of_name() {
        let pat = "lineage-{version}-{date}-*-signed.zip";
        assert_eq!(name_date("lineage-24.0-20261208-nightly-dodge-signed.zip", pat, "dodge").as_deref(), Some("20261208"));
        assert_eq!(name_date("24.0-20261208", pat, "dodge").as_deref(), Some("20261208"));
        assert_eq!(name_date("ksu-patched-init_boot-20261208.img", pat, "dodge").as_deref(), Some("20261208"));
        assert_eq!(name_date("recovery.img", pat, "dodge"), None);
        assert_eq!(name_date("lineage", pat, "dodge"), None);
    }

    #[test]
    fn prune_keeps_the_named_range() {
        assert!(keep_date("20261208", "20261201", "20261231"));
        assert!(keep_date("20261201", "20261201", "20261231"));
        assert!(keep_date("20261231", "20261201", "20261231"));
        assert!(!keep_date("20261130", "20261201", "20261231"));
        assert!(!keep_date("20270101", "20261201", "20261231"));
        assert!(keep_date("20200101", "", "20261231"));
        assert!(!keep_date("20270101", "", "20261231"));
        assert!(keep_date("20261208", "20261201", ""));
        assert!(!keep_date("20261108", "20261201", ""));
    }

    #[test]
    fn prune_bounds_take_the_page_date_format() {
        assert_eq!(date_bound("2026-12-01", "Keep from").unwrap(), "20261201");
        assert_eq!(date_bound("", "Keep from").unwrap(), "");
        assert!(date_bound("soon", "Keep from").is_err());
    }

    #[test]
    fn extract_ksud_reads_the_bundled_binary() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("dodge-ksud-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let apk = dir.join("manager.apk");
        let mut w = zip::ZipWriter::new(fs::File::create(&apk).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        w.start_file("lib/arm64-v8a/libksud.so", opts).unwrap();
        w.write_all(b"#!/bin/sh\n").unwrap();
        w.finish().unwrap();
        let out = dir.join("ksud");
        extract_ksud(&apk, "arm64-v8a", &out).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"#!/bin/sh\n");
        // Another ABI name still finds the one bundled binary.
        extract_ksud(&apk, "x86_64", &out).unwrap();
        assert!(extract_ksud(&apk, "", &out).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes_read_as_gb_and_mb() {
        assert_eq!(human(6_900_000_000), "6.9 GB");
        assert_eq!(human(12_000_000), "12 MB");
        assert_eq!(human(1), "1 MB");
    }
}
