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
    path::PathBuf,
    process::Child,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Mutex,
    },
    time::Duration,
};
use tauri::AppHandle;

pub struct Toolbox {
    pub(crate) app: AppHandle,
    pub(crate) settings: Settings,
    pub(crate) target: Mutex<Option<Target>>, // the build picked in step 1, shared by the later steps
    pub(crate) running: Mutex<Option<Child>>, // the child process currently streaming to the log
    pub(crate) cancelled: AtomicBool,         // set by Cancel; checked by the wait loops and downloads
    pub(crate) http: ureq::Agent,
}

impl Toolbox {
    pub fn new(app: AppHandle) -> Self {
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
            settings: Settings::load(),
            target: Mutex::new(None),
            running: Mutex::new(None),
            cancelled: AtomicBool::new(false),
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

    pub(crate) fn need_target<T>(&self, f: impl FnOnce(&Target) -> T) -> R<T> {
        lock(&self.target).as_ref().map(f).ok_or_else(|| "Pick a build first (step 1).".into())
    }

    // --- Steps. Each returns a short result string (or an object) for the UI. ---
    pub fn step(&self, name: &str, args: &Value) -> Value {
        if name != "status" {
            self.cancelled.store(false, SeqCst);
        }
        let arg = |k: &str| args[k].as_str().unwrap_or_default().to_string();
        let r = match name {
            "status" => Ok(self.status()),
            "pickBuild" => self.pick_build(&arg("build")),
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
