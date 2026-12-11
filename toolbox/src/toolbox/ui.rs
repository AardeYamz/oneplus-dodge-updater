//! What the page sees: `log` and `progress` events, plus the two window actions that shell out (open the data folder,
//! run the PowerShell script).
use crate::toolbox::Toolbox;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
use tauri::Emitter;

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

impl Toolbox {
    /// One `log` event for the page. `proc::run` batches this: a step can produce a lot of output.
    /// The same text is appended to artifacts\log.txt, so the record outlives the window and any trimming of the pane.
    pub(crate) fn log(&self, text: &str, kind: &str) {
        let _ = self.app.emit("log", json!({ "text": text, "kind": kind }));
        let file = self.artifact(&["log.txt"]);
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&file) {
            let _ = f.write_all(text.as_bytes());
            if !text.ends_with('\n') {
                let _ = f.write_all(b"\n");
            }
        }
    }

    /// Keep log.txt to about 8 MB: rename it before a new run writes more.
    pub(crate) fn rotate_log(&self) {
        let file = self.artifact(&["log.txt"]);
        if fs::metadata(&file).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
            let _ = fs::rename(&file, self.artifact(&["log.1.txt"]));
        }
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
