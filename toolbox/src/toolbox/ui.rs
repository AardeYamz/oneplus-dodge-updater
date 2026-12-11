//! What the page sees: `log` and `progress` events, plus the two window actions that shell out (open the data folder,
//! run the PowerShell script).
use crate::toolbox::Toolbox;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};
use tauri::Emitter;

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

impl Toolbox {
    /// One `log` event for the page. `proc::run` batches this: a step can produce a lot of output.
    pub(crate) fn log(&self, text: &str, kind: &str) {
        let _ = self.app.emit("log", json!({ "text": text, "kind": kind }));
    }

    pub(crate) fn progress(&self, p: Value) {
        let _ = self.app.emit("progress", p);
    }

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
        std::os::windows::process::CommandExt::creation_flags(&mut c, DETACHED_PROCESS);
        let _ = c.spawn();
    }
}
