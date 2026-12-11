// Everything that touches the phone, the network or the disk (main.js in the Electron version).
// Steps run on a worker thread; output reaches the UI as `log` and `progress` events.
use crate::parse::{self, RemoteFile, Release};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter};

type R<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

const RECOVERY_SIZE: u64 = 104_857_600;
// The UI offers to stop a command that looks stuck. A flash normally takes seconds, so it is timed from its start. A sideload
// takes minutes and sits silent near 47% while the phone installs, so it is timed from its last output.
const FLASH_STALL: Duration = Duration::from_secs(30);
const STALL_AGAIN: Duration = Duration::from_secs(120); // also the sideload's first delay
const API: &str = "https://download.lineageos.org/api/v2/devices";

/// Append a row to the timings CSV, writing the header first if the file is new.
fn append_row(file: &Path, row: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let new = !file.exists();
    let mut f = fs::OpenOptions::new().create(true).append(true).open(file)?;
    if new {
        f.write_all(b"unix_time,action,seconds,longest_silence_seconds,exit_code
")?;
    }
    f.write_all(row.as_bytes())
}

/// Exit code (None when the process was killed or could not report one) and all of its output.
pub struct Out {
    code: Option<i32>,
    out: String,
}

/// The build picked in step 1, shared by the later steps.
struct Target {
    release: Release,
    date: String,
    dir: PathBuf,
    zip: PathBuf,
    local_zip: bool, // the zip was chosen by hand: verify it, never remove or download over it
    pushed_at: Option<u64>, // phone clock (epoch seconds) when init_boot was pushed; patched images must be newer
}

/// Holds the "a step is running" flag, and frees it when dropped.
struct Busy<'a>(&'a AtomicBool);

impl<'a> Busy<'a> {
    fn claim(flag: &'a AtomicBool) -> Option<Self> {
        (!flag.swap(true, SeqCst)).then(|| Busy(flag))
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

pub struct Toolbox {
    app: AppHandle,
    settings_file: PathBuf,
    settings: Mutex<Map<String, Value>>,
    target: Mutex<Option<Target>>,
    running: Mutex<Option<Child>>, // the child process currently streaming to the log
    cancelled: AtomicBool,         // set by Cancel; checked by the wait loops and downloads
    busy: AtomicBool,              // a step is running; see `Busy`
    http: ureq::Agent,
}

impl Toolbox {
    pub fn new(app: AppHandle) -> Self {
        // App/repo folder (holds scripts\): one up from toolbox\ in a dev build, next to the exe in a release build.
        let app_root = if cfg!(debug_assertions) {
            Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
        } else {
            std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
        };
        // Tiny .env reader (KEY=value lines) so the data location can be set without editing code. Real env vars win.
        let dotenv: Vec<(String, String)> =
            fs::read_to_string(app_root.join(".env")).unwrap_or_default().lines().filter_map(parse::env_line).collect();
        let var = |k: &str| std::env::var(k).ok().or_else(|| dotenv.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()));
        // Data root: where artifacts\ and platform-tools\ live (the app/repo folder unless DODGE_DATA_ROOT is set, e.g. in .env).
        let data_root = var("DODGE_DATA_ROOT").unwrap_or_else(|| app_root.display().to_string());
        let platform_tools =
            var("DODGE_PLATFORM_TOOLS").unwrap_or_else(|| Path::new(&data_root).join("platform-tools").display().to_string());
        let defaults = json!({
            "root": app_root.display().to_string(),
            "dataRoot": data_root,
            "platformTools": platform_tools,
            "device": "dodge",
            "gapps": r"artifacts\mindthegapps\MindTheGapps-17.0.0-arm64-20261006_111038.zip",
            "foxZip": r"artifacts\orangefox\OrangeFox-R12.0_2-dodge.zip",
            "kmi": "android15-6.6",
        });
        let mut settings = defaults.as_object().unwrap().clone();
        let (settings_file, saved) = settings_paths();
        if let Some(Value::Object(m)) = saved.iter().find_map(|f| serde_json::from_slice(&fs::read(f).ok()?).ok()) {
            settings.extend(m);
        }
        // The proxy comes from HTTP(S)_PROXY / NO_PROXY by default. Only connecting is timed: images are multi-GB.
        let http = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(30)));
        #[cfg(windows)]
        let http = http.tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier) // the Windows certificate store
                .build(),
        );
        Self {
            app,
            settings_file,
            settings: Mutex::new(settings),
            target: Mutex::new(None),
            running: Mutex::new(None),
            cancelled: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            http: http.build().into(),
        }
    }

    // --- Settings ---
    pub fn settings(&self) -> Value {
        Value::Object(self.settings.lock().unwrap().clone())
    }

    pub fn set_settings(&self, s: Map<String, Value>) -> Value {
        let mut cur = self.settings.lock().unwrap();
        cur.extend(s);
        if let Some(dir) = self.settings_file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&self.settings_file, serde_json::to_string_pretty(&*cur).unwrap_or_default());
        Value::Object(cur.clone())
    }

    fn s(&self, key: &str) -> String {
        match self.settings.lock().unwrap().get(key) {
            Some(Value::String(v)) => v.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }
    }

    pub fn abs(&self, p: &str) -> PathBuf {
        if Path::new(p).is_absolute() { PathBuf::from(p) } else { Path::new(&self.s("dataRoot")).join(p) }
    }

    /// Downloads and flash images live under artifacts\.
    fn artifact(&self, parts: &[&str]) -> PathBuf {
        let mut p = self.abs("artifacts");
        p.extend(parts);
        p
    }

    // --- Output to the UI ---
    fn log(&self, text: &str, kind: &str) {
        let _ = self.app.emit("log", json!({ "text": text, "kind": kind }));
    }

    fn progress(&self, p: Value) {
        let _ = self.app.emit("progress", p);
    }

    // --- Processes ---
    /// Prefer adb/fastboot from the chosen platform-tools folder; an old adb (1.0.39) on PATH fails on 3 GB sideloads.
    fn tool(&self, name: &str) -> PathBuf {
        let exe = Path::new(&self.s("platformTools")).join(if cfg!(windows) { format!("{name}.exe") } else { name.into() });
        if exe.exists() { exe } else { PathBuf::from(name) }
    }

    /// Run a command and stream its output to the log (unless quiet).
    fn run(&self, cmd: &Path, args: &[&str], quiet: bool) -> Out {
        if !quiet {
            let base = cmd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.log(&format!("> {base} {}", args.join(" ")), "cmd");
        }
        let mut c = Command::new(cmd);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => {
                let msg = format!("spawn {}: {e}", cmd.display());
                if !quiet {
                    self.log(&msg, "err");
                }
                return Out { code: Some(-1), out: msg };
            }
        };
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let pipes: [Option<Box<dyn Read + Send>>; 2] =
            [child.stdout.take().map(|p| Box::new(p) as _), child.stderr.take().map(|p| Box::new(p) as _)];
        for mut pipe in pipes.into_iter().flatten() {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut buf = [0u8; 8192];
                while let Ok(n @ 1..) = pipe.read(&mut buf) {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);

        // A quiet child stays local; a logged one is parked in `running` so Cancel can kill it.
        let mut local = None;
        if quiet { local = Some(child) } else { *self.running.lock().unwrap() = Some(child) }
        let mut with_child = |f: &mut dyn FnMut(&mut Child)| {
            if quiet {
                local.as_mut().map(|c| f(c));
            } else if let Some(c) = self.running.lock().unwrap().as_mut() {
                f(c);
            }
        };

        let mut out = String::new();
        let mut exited_at: Option<Instant> = None;
        let watch = args.first().copied().filter(|a| !quiet && matches!(*a, "flash" | "sideload"));
        let started = Instant::now();
        let mut since = started;
        let (mut last_output, mut longest_silence) = (started, Duration::ZERO);
        let mut warn_after = if watch == Some("flash") { FLASH_STALL } else { STALL_AGAIN };
        loop {
            if let Some(kind) = watch.filter(|_| exited_at.is_none() && since.elapsed() >= warn_after) {
                let _ = self.app.emit("stall", json!({ "kind": kind, "secs": since.elapsed().as_secs() }));
                warn_after = since.elapsed() + STALL_AGAIN;
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(chunk) => {
                    let text = String::from_utf8_lossy(&chunk);
                    if !quiet {
                        self.log(&text, "out");
                    }
                    out.push_str(&text);
                    longest_silence = longest_silence.max(last_output.elapsed());
                    last_output = Instant::now();
                    if watch == Some("sideload") {
                        since = Instant::now();
                        warn_after = STALL_AGAIN;
                        let _ = self.app.emit("stall", Value::Null); // it moved again
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => match exited_at {
                    // Exited but a pipe is still open (a daemon it started inherited it): stop reading after a moment.
                    Some(t) if t.elapsed() > Duration::from_millis(500) => break,
                    Some(_) => {}
                    None => with_child(&mut |c| {
                        if matches!(c.try_wait(), Ok(Some(_))) {
                            exited_at = Some(Instant::now());
                        }
                    }),
                },
            }
        }
        let child = if quiet { local } else { self.running.lock().unwrap().take() };
        let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
        if let Some(kind) = watch {
            let _ = self.app.emit("stall", Value::Null); // closes the prompt if it is still open
            if kind == "flash" && code != Some(0) && self.cancelled.load(SeqCst) {
                self.log("Flash stopped, so the partition may be half written. Restart the phone into the bootloader (hold Power + Volume Up, then Power + Volume Down) and run this step again before booting that partition.", "err");
            }
        }
        if !quiet {
            let longest_silence = longest_silence.max(last_output.elapsed());
            let base = cmd.file_stem().unwrap_or_default().to_string_lossy();
            let target = args.last().map(|a| file_name(Path::new(a))).unwrap_or_default();
            let what = format!("{base} {} {target}", args.first().unwrap_or(&""));
            self.record(&what, started.elapsed(), Some(longest_silence), code);
        }
        Out { code, out }
    }

    /// Log how long something took and append it to artifacts	imings.csv, which is what the stall delays are tuned from.
    fn record(&self, what: &str, took: Duration, silence: Option<Duration>, code: Option<i32>) {
        let secs = |d: Duration| format!("{:.1}", d.as_secs_f64());
        let silence = silence.map(secs).unwrap_or_default();
        let note = if silence.is_empty() { String::new() } else { format!(" (longest silence {silence}s)") };
        self.log(&format!("{what} took {}s{note}", secs(took)), "info");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let code = code.map(|c| c.to_string()).unwrap_or_default();
        let row = format!("{now},\"{}\",{},{silence},{code}
", what.replace('"', "'"), secs(took));
        if let Err(e) = append_row(&self.artifact(&["timings.csv"]), &row) {
            self.log(&format!("Could not write timings.csv: {e}"), "err");
        }
    }

    fn adb(&self, args: &[&str], quiet: bool) -> Out {
        self.run(&self.tool("adb"), args, quiet)
    }

    fn fastboot(&self, args: &[&str], quiet: bool) -> Out {
        self.run(&self.tool("fastboot"), args, quiet)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, SeqCst);
        if let Some(c) = self.running.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }

    fn check_cancel(&self) -> R<()> {
        if self.cancelled.load(SeqCst) { Err("Cancelled.".into()) } else { Ok(()) }
    }

    /// Sleep, but wake early on Cancel.
    fn sleep(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end && !self.cancelled.load(SeqCst) {
            thread::sleep(Duration::from_millis(100));
        }
    }

    // --- Device state ---
    fn device_state(&self) -> String {
        let a = self.adb(&["devices"], true);
        let f = self.fastboot(&["devices"], true);
        if a.code == Some(0) {
            if let Some(s) = parse::adb_state(&a.out) {
                return s; // device | sideload | recovery | unauthorized
            }
        }
        if f.code == Some(0) && parse::is_fastboot(&f.out) {
            return "fastboot".into();
        }
        if a.code == Some(0) { "none".into() } else { "no adb".into() }
    }

    fn wait_for(&self, state: &str, timeout_sec: u64) -> R<()> {
        self.log(&format!("Waiting for the phone in '{state}' mode..."), "info");
        for _ in 0..timeout_sec / 3 {
            self.check_cancel()?;
            if self.device_state() == state {
                return Ok(());
            }
            self.sleep(3000);
        }
        self.check_cancel()?;
        Err(format!("Phone never reached '{state}' mode."))
    }

    fn wait_boot(&self) -> R<()> {
        self.wait_for("device", 900)?;
        self.log("Waiting for boot to complete...", "info");
        loop {
            self.check_cancel()?;
            if self.adb(&["shell", "getprop", "sys.boot_completed"], true).out.trim() == "1" {
                return Ok(());
            }
            self.sleep(5000);
        }
    }

    fn prop(&self, name: &str) -> String {
        self.adb(&["shell", "getprop", name], true).out.trim().to_string()
    }

    /// Refuse to continue unless exactly one device is attached and it is a `dodge`. Every flash path goes through
    /// `to_bootloader`, which calls this before it reboots the phone and again once it is in fastboot.
    fn guard_device(&self) -> R<()> {
        let fastboot = self.device_state() == "fastboot";
        let list = if fastboot { self.fastboot(&["devices"], true) } else { self.adb(&["devices"], true) };
        let n = parse::device_count(&list.out);
        if n != 1 {
            return Err(format!("Expected exactly one attached device, found {n}. Unplug the others and retry."));
        }
        let product = if fastboot {
            parse::fastboot_product(&self.fastboot(&["getvar", "product"], true).out)
        } else {
            Some(self.prop("ro.product.device")).filter(|p| !p.is_empty())
        };
        match product {
            Some(p) if parse::is_dodge(&p, fastboot) => Ok(()),
            Some(p) => Err(format!("Attached device is '{p}', not dodge. Refusing to flash.")),
            None => Err("Could not read the device model. Refusing to flash (expected dodge).".into()),
        }
    }

    fn to_bootloader(&self) -> R<()> {
        self.guard_device()?;
        if self.device_state() != "fastboot" {
            must(self.adb(&["reboot", "bootloader"], false))?;
            self.wait_for("fastboot", 60)?;
            self.guard_device()?;
        }
        Ok(())
    }

    // --- Downloads ---
    /// Make `out` match the published SHA-256: keep it if it does, otherwise remove it and download it again.
    fn download(&self, f: &RemoteFile, out: &Path) -> R<()> {
        if out.exists() {
            self.log(&format!("Checking {}...", f.filename), "info");
            if self.sha256(out)? == f.sha256 {
                self.log(&format!("Already have {} (SHA-256 OK)", f.filename), "ok");
                return Ok(());
            }
            self.log(&format!("{} does not match the published SHA-256. Removing it.", f.filename), "err");
            fs::remove_file(out).map_err(err)?;
        }
        self.log(&format!("Downloading {}", f.url), "info");
        let res = self.http.get(&f.url).call().map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("Download failed ({code}): {}", f.url),
            e => e.to_string(),
        })?;
        let mut last = Instant::now() - Duration::from_secs(1);
        save_verified(res.into_body().into_reader(), out, &f.sha256, |done| {
            self.check_cancel()?;
            if last.elapsed() >= Duration::from_millis(250) {
                // keep IPC traffic down on multi-GB files
                last = Instant::now();
                self.progress(json!({ "label": f.filename, "done": done, "total": f.size }));
            }
            Ok(())
        })?;
        self.progress(Value::Null);
        self.log(&format!("{} SHA-256 OK", f.filename), "ok");
        Ok(())
    }

    fn sha256(&self, file: &Path) -> R<String> {
        let mut f = fs::File::open(file).map_err(err)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            self.check_cancel()?;
            match f.read(&mut buf).map_err(err)? {
                0 => break,
                n => h.update(&buf[..n]),
            }
        }
        Ok(hex(h))
    }

    /// Path of a downloaded build image, re-checked against its published SHA-256 right before it is used.
    fn verified_image(&self, name: &str) -> R<PathBuf> {
        let (path, want) = self.need_target(|t| {
            let want = t.release.images.iter().find(|i| i.filename == name).map(|i| i.sha256.clone());
            (t.dir.join(name), want)
        })?;
        if !path.is_file() {
            return Err(format!("Missing {}. Run \"Download and verify\" first.", path.display()));
        }
        if Some(self.sha256(&path)?) != want {
            return Err(format!("{name} does not match the published SHA-256. Run \"Download and verify\" again."));
        }
        Ok(path)
    }

    // --- Build selection ---
    fn builds(&self) -> R<Value> {
        let url = format!("{API}/{}/builds", self.s("device"));
        serde_json::from_reader(self.http.get(&url).call().map_err(err)?.into_body().into_reader()).map_err(err)
    }

    fn list_builds(&self) -> R<Value> {
        let list = parse::list_builds(&self.builds()?);
        Ok(list.into_iter().map(|(date, filename, size)| json!({ "date": date, "filename": filename, "size": size })).collect())
    }

    /// `file` (a ROM zip already on disk) wins over `build`. It must be a nightly the API still lists, because the
    /// published SHA-256 and the matching recovery.img / init_boot.img come from there.
    fn latest(&self, build: &str, file: &str) -> R<Value> {
        let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let wanted = if file.is_empty() {
            build.to_string()
        } else {
            parse::lineage_version(&name).ok_or_else(|| format!("'{name}' is not a LineageOS nightly zip name."))?.1
        };
        let release = parse::pick_release(&self.builds()?, &wanted)?;
        if !file.is_empty() && release.rom.filename != name {
            return Err(format!("The API lists {} for that date, not {name}.", release.rom.filename));
        }
        let filename = release.rom.filename.clone();
        let (major, date) = parse::lineage_version(&filename).ok_or("Unexpected build filename in the API response.")?;
        let r = json!({ "filename": filename, "size": release.rom.size, "major": major });
        let t = Target {
            dir: self.artifact(&["builds", &format!("{major}-{date}")]),
            zip: if file.is_empty() { self.artifact(&["lineage", &filename]) } else { PathBuf::from(file) },
            local_zip: !file.is_empty(),
            release,
            pushed_at: None,
            date,
        };
        *self.target.lock().unwrap() = Some(t);
        Ok(r)
    }

    fn need_target<T>(&self, f: impl FnOnce(&Target) -> T) -> R<T> {
        self.target.lock().unwrap().as_ref().map(f).ok_or_else(|| "Pick a build first (step 1).".into())
    }

    // --- Steps. Each returns a short result string (or an object) for the UI. ---
    pub fn step(&self, name: &str, args: &Value) -> Value {
        // Status and the build list only read, so they run beside a step. Every other step runs alone: a second one
        // would clear the first one's Cancel and take over `running`.
        let _busy = if name == "status" || name == "listBuilds" {
            None
        } else {
            let Some(busy) = Busy::claim(&self.busy) else {
                return json!({ "ok": false, "error": "busy" });
            };
            self.cancelled.store(false, SeqCst);
            Some(busy)
        };
        let arg = |k: &str| args[k].as_str().unwrap_or_default().to_string();
        let timed = _busy.is_some();
        let started = Instant::now();
        let r = match name {
            "status" => Ok(self.status()),
            "listBuilds" => self.list_builds(),
            "pickBuild" => self.pick_build(&arg("build"), &arg("file")),
            "download" => self.step_download().map(Value::from),
            "extractFox" => self.extract_fox().map(Value::from),
            "flashLineageRecovery" => self.flash_lineage_recovery().map(Value::from),
            "sideloadRom" => self.sideload_rom().map(Value::from),
            "sideloadGapps" => self.sideload_gapps().map(Value::from),
            "waitBoot" => self.wait_boot().map(|_| format!("Booted: {}", self.prop("ro.lineage.version")).into()),
            "flashFox" => self.flash_fox().map(Value::from),
            "pushInitBoot" => self.push_init_boot().map(Value::from),
            "pullAndFlashKsu" => self.pull_and_flash_ksu().map(Value::from),
            "rollbackRoot" => self.rollback_root().map(Value::from),
            "reboot" => self.reboot(&arg("to")).map(Value::from),
            "custom" => self.custom(&arg("line")).map(Value::from),
            _ => Err(format!("Unknown step: {name}")),
        };
        if timed {
            // The whole step, including waits for the phone. Exit code: 0 ok, 1 failed or cancelled.
            self.record(&format!("step {name}"), started.elapsed(), None, Some(i32::from(r.is_err())));
        }
        match r {
            Ok(result) => json!({ "ok": true, "result": result }),
            Err(e) => {
                self.log(&e, "err");
                self.progress(Value::Null);
                json!({ "ok": false, "error": e })
            }
        }
    }

    fn status(&self) -> Value {
        let state = self.device_state();
        let mut info = json!({ "state": state });
        if state == "device" {
            info["version"] = self.prop("ro.lineage.version").into();
            info["kernel"] = self.adb(&["shell", "uname", "-r"], true).out.trim().into();
            info["slot"] = self.prop("ro.boot.slot_suffix").into();
        }
        let v = self.adb(&["--version"], true);
        info["adbVersion"] = parse::adb_version(&v.out).unwrap_or_else(|| "adb not found".into()).into();
        info
    }

    fn pick_build(&self, build: &str, file: &str) -> R<Value> {
        let t = self.latest(build, file)?;
        let current = if self.device_state() == "device" { self.prop("ro.lineage.version") } else { String::new() };
        let major = t["major"].as_str().unwrap_or_default();
        let major_change = !current.is_empty() && !current.starts_with(&format!("{major}."));
        Ok(json!({ "filename": t["filename"], "size": t["size"], "current": current, "majorChange": major_change }))
    }

    fn step_download(&self) -> R<&'static str> {
        let (release, dir, zip, local_zip) = self.need_target(|t| (t.release.clone(), t.dir.clone(), t.zip.clone(), t.local_zip))?;
        fs::create_dir_all(&dir).map_err(err)?;
        if local_zip {
            self.log(&format!("Checking {}...", zip.display()), "info");
            if self.sha256(&zip)? != release.rom.sha256 {
                return Err(format!("{} does not match the published SHA-256.", zip.display()));
            }
            self.log(&format!("{} SHA-256 OK", release.rom.filename), "ok");
        } else {
            fs::create_dir_all(zip.parent().unwrap()).map_err(err)?;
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

    fn extract_fox(&self) -> R<&'static str> {
        let zip = self.abs(&self.s("foxZip"));
        if !zip.exists() {
            return Err(format!("Missing {}", zip.display()));
        }
        let dest = self.artifact(&["fox-extract"]);
        self.log(&format!("> extract {} -> {}", zip.display(), dest.display()), "cmd");
        unzip(&zip, &dest, || self.check_cancel())?;
        if !size_is(&dest.join("recovery.img"), RECOVERY_SIZE) {
            return Err("OrangeFox recovery.img is truncated. Do not flash it.".into());
        }
        Ok("OrangeFox recovery.img ready (104857600 bytes).")
    }

    fn flash_lineage_recovery(&self) -> R<&'static str> {
        let img = self.verified_image("recovery.img")?;
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "recovery", &path_str(&img)], false))?;
        must(self.fastboot(&["reboot", "recovery"], false))?;
        Ok("On the phone: Apply update -> Apply from ADB, then run the next step.")
    }

    fn sideload_rom(&self) -> R<&'static str> {
        let zip = self.need_target(|t| t.zip.clone())?;
        self.wait_for("sideload", 180)?;
        self.sideload(&zip)?;
        Ok("Wait for the phone to say it finished. Then on the phone: Advanced -> Reboot to recovery, then Apply update -> Apply from ADB.")
    }

    fn sideload_gapps(&self) -> R<&'static str> {
        let zip = self.abs(&self.s("gapps"));
        if !zip.exists() {
            return Err(format!("Missing {}", zip.display()));
        }
        self.wait_for("sideload", 180)?;
        self.sideload(&zip)?;
        Ok("Answer Yes to the signature warning. Then tap Reboot system now.")
    }

    /// Stopping near 47% is normal and can exit non-zero, so the output decides (see `parse::sideload_ok`).
    fn sideload(&self, zip: &Path) -> R<()> {
        let r = self.adb(&["sideload", &path_str(zip)], false);
        self.check_cancel()?;
        if parse::sideload_ok(&r.out) {
            return Ok(());
        }
        Err(format!("Sideload of {} did not finish. Check the phone and the log, then run this step again.", file_name(zip)))
    }

    fn flash_fox(&self) -> R<&'static str> {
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

    fn push_init_boot(&self) -> R<String> {
        let img = self.verified_image("init_boot.img")?;
        let date = self.need_target(|t| t.date.clone())?;
        // Phone clock before the push: the patched image must be written after this.
        let now: u64 = must(self.adb(&["shell", "date", "+%s"], true))?.trim().parse().map_err(|_| "Could not read the phone's clock.")?;
        must(self.adb(&["push", &path_str(&img), &format!("/sdcard/Download/init_boot_{date}.img")], false))?;
        if let Some(t) = self.target.lock().unwrap().as_mut() {
            t.pushed_at = Some(now);
        }
        let kernel = self.adb(&["shell", "uname", "-r"], true).out.trim().to_string();
        Ok(format!(
            "Kernel {kernel}. In KernelSU-Next: Install -> Select and patch a file -> init_boot_{date}.img, and set the KMI to {} by hand.",
            self.s("kmi")
        ))
    }

    fn pull_and_flash_ksu(&self) -> R<&'static str> {
        let (date, pushed_at) = self.need_target(|t| (t.date.clone(), t.pushed_at))?;
        let pushed_at = pushed_at.ok_or("Run \"Push init_boot\" first: the patched image must be newer than that push.")?;
        // `stat` fails when the glob matches nothing; an empty listing is reported by newest_patched.
        let ls = self.adb(&["shell", "stat -c '%Y %n' /sdcard/Download/kernelsu_next_patched_*.img 2>/dev/null"], true).out;
        let remote = parse::newest_patched(&ls, pushed_at)?;
        let out = self.artifact(&["images", &format!("ksu-patched-init_boot-{date}.img")]);
        fs::create_dir_all(out.parent().unwrap()).map_err(err)?;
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

    fn rollback_root(&self) -> R<&'static str> {
        let img = self.verified_image("init_boot.img")?;
        self.to_bootloader()?;
        must(self.fastboot(&["flash", "init_boot", &path_str(&img)], false))?;
        must(self.fastboot(&["reboot"], false))?;
        Ok("Stock init_boot restored.")
    }

    fn reboot(&self, to: &str) -> R<String> {
        let args: Vec<&str> = if to == "system" { vec!["reboot"] } else { vec!["reboot", to] };
        if self.device_state() == "fastboot" { must(self.fastboot(&args, false))? } else { must(self.adb(&args, false))? };
        Ok(format!("Rebooting to {to}."))
    }

    /// One-off adb/fastboot command, limited to the commands `parse::check_custom` allows.
    fn custom(&self, line: &str) -> R<&'static str> {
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

    // --- Other window actions ---
    pub fn open_root(&self) {
        let dir = self.s("dataRoot");
        let opener = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
        let _ = Command::new(opener).arg(dir).spawn();
    }

    /// Hand off to the original PowerShell script in its own console window.
    pub fn run_script(&self) {
        let root = PathBuf::from(self.s("root"));
        let script = root.join("scripts").join("update-lineage.ps1");
        let mut c = Command::new("cmd.exe");
        c.args(["/c", "start", "powershell", "-NoExit", "-ExecutionPolicy", "Bypass", "-File"]).arg(script);
        c.current_dir(&root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0000_0008); // DETACHED_PROCESS
        let _ = c.spawn();
    }
}

/// Stream `body` into `<out>.part` and rename it to `out` only if its SHA-256 is `sha256`. A short, wrong or
/// interrupted download leaves nothing behind. `on_chunk` gets the byte count so far and can stop the download.
fn save_verified(mut body: impl Read, out: &Path, sha256: &str, mut on_chunk: impl FnMut(u64) -> R<()>) -> R<()> {
    let tmp = PathBuf::from(format!("{}.part", out.display()));
    let mut write = || -> R<()> {
        let mut file = BufWriter::with_capacity(1 << 20, fs::File::create(&tmp).map_err(err)?);
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut done = 0u64;
        loop {
            on_chunk(done)?;
            let n = body.read(&mut buf).map_err(err)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(err)?;
            h.update(&buf[..n]);
            done += n as u64;
        }
        file.flush().map_err(err)?;
        drop(file);
        if hex(h) != sha256 {
            return Err(format!("SHA-256 mismatch after {done} bytes of {}. The download was removed; retry.", file_name(out)));
        }
        fs::rename(&tmp, out).map_err(err)
    };
    let r = write();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Extract `zip` into `dest`, skipping entries whose names would land outside it (`../x`, absolute paths).
fn unzip(zip: &Path, dest: &Path, cancelled: impl Fn() -> R<()>) -> R<()> {
    let mut a = zip::ZipArchive::new(fs::File::open(zip).map_err(err)?).map_err(err)?;
    for i in 0..a.len() {
        cancelled()?;
        let mut e = a.by_index(i).map_err(err)?;
        let Some(rel) = e.enclosed_name() else { continue };
        let p = dest.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&p).map_err(err)?;
            continue;
        }
        fs::create_dir_all(p.parent().unwrap()).map_err(err)?;
        let mut o = BufWriter::new(fs::File::create(&p).map_err(err)?);
        std::io::copy(&mut e, &mut o).map_err(err)?;
        o.flush().map_err(err)?;
    }
    Ok(())
}

fn must(r: Out) -> R<String> {
    match r.code {
        Some(0) => Ok(r.out),
        Some(c) => Err(format!("Command failed (exit {c}).")),
        None => Err("Command failed (exit null).".into()),
    }
}

fn size_is(file: &Path, bytes: u64) -> bool {
    fs::metadata(file).is_ok_and(|m| m.len() == bytes)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn path_str(p: &Path) -> String {
    p.display().to_string()
}

/// Where settings.json is written, then the files to read it from. Same folder the Electron build used
/// (%APPDATA%\Dodge Toolbox), falling back to the one `npm start` used (%APPDATA%\dodge-toolbox).
fn settings_paths() -> (PathBuf, Vec<PathBuf>) {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
    }
    .unwrap_or_default();
    let main = base.join("Dodge Toolbox").join("settings.json");
    let legacy = base.join("dodge-toolbox").join("settings.json");
    (main.clone(), vec![main, legacy])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_step_runs_at_a_time() {
        let flag = AtomicBool::new(false);
        let first = Busy::claim(&flag);
        assert!(first.is_some());
        thread::scope(|s| assert!(s.spawn(|| Busy::claim(&flag).is_none()).join().unwrap()));
        drop(first);
        assert!(Busy::claim(&flag).is_some());
    }

    #[test]
    fn unzip_skips_entries_outside_the_destination() {
        let base = std::env::temp_dir().join(format!("dodge-unzip-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dest = base.join("dest");
        fs::create_dir_all(&dest).unwrap();
        let zip_path = base.join("crafted.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for name in ["recovery.img", "../escaped.txt", "sub/../../escaped2.txt"] {
                w.start_file(name, opts).unwrap();
                w.write_all(b"x").unwrap();
            }
            w.finish().unwrap();
        }
        unzip(&zip_path, &dest, || Ok(())).unwrap();
        assert!(dest.join("recovery.img").exists());
        assert!(!base.join("escaped.txt").exists() && !base.join("escaped2.txt").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn downloads_are_kept_only_when_the_hash_matches() {
        let base = std::env::temp_dir().join(format!("dodge-download-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let out = base.join("init_boot.img");
        let part = base.join("init_boot.img.part");
        // SHA-256 of "abc"
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(save_verified(&b"ab"[..], &out, abc, |_| Ok(())).unwrap_err().contains("mismatch")); // cut short
        assert!(!out.exists() && !part.exists());
        assert!(save_verified(&b"abc"[..], &out, abc, |_| Err("Cancelled.".into())).is_err());
        assert!(!out.exists() && !part.exists());
        save_verified(&b"abc"[..], &out, abc, |_| Ok(())).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"abc");
        assert!(!part.exists());
        let _ = fs::remove_dir_all(&base);
    }
}
