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
mod susfs;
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

/// What `step` can run. `toolbox/ui/renderer.js` calls these by id, so a rename here changes the page.
#[derive(Clone, Copy)]
enum Step {
    Status,
    ListBuilds,
    PickBuild,
    Download,
    ExtractFox,
    FlashLineageRecovery,
    SideloadRom,
    SideloadGapps,
    WaitBoot,
    FlashFox,
    PushInitBoot,
    PatchKsu,
    PullAndFlashKsu,
    RollbackRoot,
    PruneScan,
    PruneRun,
    Reboot,
    Custom,
    BackupBoot,
    BuildSusfs,
    FlashSusfs,
    RollbackSusfs,
    SusfsCheck,
}

impl Step {
    fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "status" => Self::Status,
            "listBuilds" => Self::ListBuilds,
            "pickBuild" => Self::PickBuild,
            "download" => Self::Download,
            "extractFox" => Self::ExtractFox,
            "flashLineageRecovery" => Self::FlashLineageRecovery,
            "sideloadRom" => Self::SideloadRom,
            "sideloadGapps" => Self::SideloadGapps,
            "waitBoot" => Self::WaitBoot,
            "flashFox" => Self::FlashFox,
            "pushInitBoot" => Self::PushInitBoot,
            "patchKsu" => Self::PatchKsu,
            "pullAndFlashKsu" => Self::PullAndFlashKsu,
            "rollbackRoot" => Self::RollbackRoot,
            "pruneScan" => Self::PruneScan,
            "pruneRun" => Self::PruneRun,
            "reboot" => Self::Reboot,
            "custom" => Self::Custom,
            "backupBoot" => Self::BackupBoot,
            "buildSusfs" => Self::BuildSusfs,
            "flashSusfs" => Self::FlashSusfs,
            "rollbackSusfs" => Self::RollbackSusfs,
            "susfsCheck" => Self::SusfsCheck,
            _ => return None,
        })
    }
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
        let Some(step) = Step::parse(name) else {
            return json!({ "ok": false, "error": format!("Unknown step: {name}") });
        };
        // Status and the build list only read, so they run beside a step. Every other step runs alone: a second one
        // would clear the first one's Cancel and take over `running`.
        let _busy = if matches!(step, Step::Status | Step::ListBuilds) {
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
        let r = match step {
            Step::Status => Ok(self.status()),
            Step::ListBuilds => self.list_builds(),
            Step::PickBuild => self.pick_build(&arg("build"), &arg("file")),
            Step::Download => self.step_download().map(Value::from),
            Step::ExtractFox => self.extract_fox().map(Value::from),
            Step::FlashLineageRecovery => self.flash_lineage_recovery().map(Value::from),
            Step::SideloadRom => self.sideload_rom().map(Value::from),
            Step::SideloadGapps => self.sideload_gapps().map(Value::from),
            Step::WaitBoot => self.wait_boot().map(|_| format!("Booted: {}", self.prop(&self.version_prop())).into()),
            Step::FlashFox => self.flash_fox().map(Value::from),
            Step::PushInitBoot => self.push_init_boot().map(Value::from),
            Step::PatchKsu => self.patch_ksu().map(Value::from),
            Step::PullAndFlashKsu => self.pull_and_flash_ksu().map(Value::from),
            Step::RollbackRoot => self.rollback_root().map(Value::from),
            Step::PruneScan => self.prune_scan(&arg("from"), &arg("to")),
            Step::PruneRun => self.prune_run(&arg("from"), &arg("to")),
            Step::Reboot => self.reboot(&arg("to")).map(Value::from),
            Step::Custom => self.custom(&arg("line")).map(Value::from),
            Step::BackupBoot => self.backup_boot().map(Value::from),
            Step::BuildSusfs => self.build_susfs().map(Value::from),
            Step::FlashSusfs => self.flash_susfs().map(Value::from),
            Step::RollbackSusfs => self.rollback_susfs().map(Value::from),
            Step::SusfsCheck => self.susfs_check(),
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
    fn every_step_the_page_calls_is_known() {
        let page = include_str!("../../ui/renderer.js");
        let mut seen = 0;
        for before in ["{ id: '", "tb.step('", "call('"] {
            for rest in page.split(before).skip(1) {
                let id = rest.split('\'').next().unwrap();
                assert!(Step::parse(id).is_some(), "renderer.js calls {id}, which step does not know");
                seen += 1;
            }
        }
        assert!(seen >= 14, "only {seen} ids found; has renderer.js changed how it calls steps?");
        assert!(Step::parse("nope").is_none());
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
