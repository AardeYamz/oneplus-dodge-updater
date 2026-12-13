//! The Toolbox: the state every step shares, and the dispatcher that picks a step. Everything that touches the phone,
//! the network or the disk lives in a sibling module that adds methods to `Toolbox`:
//! `proc` (adb/fastboot), `device` (state and safety guards), `fetch` (downloads and hashes), `builds` (the API and the
//! picked build), `steps` (one function per step in ui/renderer.js), `settings` (settings.json and the paths from it)
//! and `ui` (log/progress events, window actions).
mod builds;
mod device;
mod fetch;
mod proc;
mod settings;
mod steps;
mod ui;

use crate::util::{lock, R};
use builds::Target;
use serde_json::{json, Map, Value};
use settings::Settings;
use std::{
    fs,
    path::PathBuf,
    process::Child,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::AppHandle;

/// How a settings string turns dry run on. Anything else is off, including an empty value.
fn dry_run_value(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

/// Every id `step` knows. `toolbox/ui/renderer.js` calls these by name, so a rename here changes the page.
pub(crate) const STEP_IDS: [&str; 17] = [
    "status",
    "listBuilds",
    "pickBuild",
    "download",
    "extractFox",
    "flashLineageRecovery",
    "sideloadRom",
    "sideloadGapps",
    "waitBoot",
    "flashFox",
    "pushInitBoot",
    "pullAndFlashKsu",
    "rollbackRoot",
    "pruneScan",
    "pruneRun",
    "reboot",
    "custom",
];

fn known_step(name: &str) -> bool {
    STEP_IDS.contains(&name)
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
    pub(crate) app: AppHandle,
    pub(crate) settings: Settings,
    pub(crate) target: Mutex<Option<Target>>, // the build picked in step 1, shared by the later steps
    pub(crate) running: Mutex<Option<Child>>, // the child process currently streaming to the log
    pub(crate) cancelled: AtomicBool,         // set by Cancel; checked by the wait loops and downloads
    busy: AtomicBool,                         // a step is running; see `Busy`
    pub(crate) http: ureq::Agent,
}

impl Toolbox {
    pub fn new(app: AppHandle) -> Self {
        // The proxy comes from HTTP(S)_PROXY / NO_PROXY by default. Connecting is timed, and so is each read: a mirror
        // that stops sending bytes must fail the step, not block it. There is no total body timeout: images are multi-GB.
        let http = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(60)));
        #[cfg(windows)]
        let http = http.tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier) // the Windows certificate store
                .build(),
        );
        Self {
            app,
            settings: Settings::load(),
            target: Mutex::new(None),
            running: Mutex::new(None),
            cancelled: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            http: http.build().into(),
        }
    }

    // --- Settings ---
    pub fn settings(&self) -> Value {
        self.settings.value()
    }

    pub fn set_settings(&self, s: Map<String, Value>) -> Value {
        self.settings.set(s)
    }

    pub(crate) fn s(&self, key: &str) -> String {
        self.settings.get(key)
    }

    pub fn abs(&self, p: &str) -> PathBuf {
        self.settings.abs(p)
    }

    /// Downloads and flash images live under artifacts\.
    pub(crate) fn artifact(&self, parts: &[&str]) -> PathBuf {
        self.settings.artifact(parts)
    }

    /// True when the settings say so: print the adb/fastboot commands instead of starting them.
    pub(crate) fn dry_run(&self) -> bool {
        dry_run_value(&self.s("dryRun"))
    }

    pub(crate) fn need_target<T>(&self, f: impl FnOnce(&Target) -> T) -> R<T> {
        lock(&self.target).as_ref().map(f).ok_or_else(|| "Pick a build first (step 1).".into())
    }

    /// The step that was running when the app last stopped, if it never reported back.
    pub(crate) fn interrupted_step(&self) -> Option<String> {
        let v: Value = serde_json::from_slice(&fs::read(self.artifact(&["last-step.json"])).ok()?).ok()?;
        v["step"].as_str().map(str::to_string)
    }

    /// Record (or clear) which step is running, so the next start can say what stopped.
    pub(crate) fn set_journal(&self, step: Option<&str>) {
        let file = self.artifact(&["last-step.json"]);
        match step {
            Some(name) => {
                let started = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                if let Some(dir) = file.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                let _ = fs::write(&file, json!({ "step": name, "started": started }).to_string());
            }
            None => {
                let _ = fs::remove_file(&file);
            }
        }
    }

    // --- Steps. Each returns a short result string (or an object) for the UI. ---
    pub fn step(&self, name: &str, args: &Value) -> Value {
        if !known_step(name) {
            return json!({ "ok": false, "error": format!("Unknown step: {name}") });
        }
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
        if timed {
            self.rotate_log();
            self.log(&format!("--- step {name} ---"), "info");
            self.set_journal(Some(name));
        }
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
            "pruneScan" => self.prune_scan(&arg("from"), &arg("to")),
            "pruneRun" => self.prune_run(&arg("from"), &arg("to")),
            "reboot" => self.reboot(&arg("to")).map(Value::from),
            "custom" => self.custom(&arg("line")).map(Value::from),
            _ => Err(format!("Unknown step: {name}")),
        };
        if timed {
            self.set_journal(None);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn dry_run_reads_the_setting() {
        for on in ["true", " TRUE ", "1", "yes", "on"] {
            assert!(dry_run_value(on), "{on} should turn dry run on");
        }
        for off in ["", "false", "0", "no", "off", "nope"] {
            assert!(!dry_run_value(off), "{off} should leave it off");
        }
    }

    #[test]
    fn every_listed_step_is_known() {
        for id in STEP_IDS {
            assert!(known_step(id), "{id} is listed but not handled");
        }
        assert!(!known_step("nope"));
    }

    #[test]
    fn only_one_step_runs_at_a_time() {
        let flag = AtomicBool::new(false);
        let first = Busy::claim(&flag);
        assert!(first.is_some());
        thread::scope(|s| assert!(s.spawn(|| Busy::claim(&flag).is_none()).join().unwrap()));
        drop(first);
        assert!(Busy::claim(&flag).is_some());
    }
}
