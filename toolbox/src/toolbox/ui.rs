//! What the page sees: `log` and `progress` events, plus the two window actions that shell out (open the data folder,
//! run the PowerShell script).
use crate::toolbox::Toolbox;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Once,
};
use tauri::Emitter;
use time::{Date, OffsetDateTime, Time};

/// `[HH:MM:SS] text`. Command output (`out`) arrives in chunks that split lines, so it is left as it is.
fn stamp<'a>(text: &'a str, kind: &str, now: Time) -> Cow<'a, str> {
    if kind == "out" {
        return text.into();
    }
    format!("[{:02}:{:02}:{:02}] {text}", now.hour(), now.minute(), now.second()).into()
}

/// Moves the previous run's log to `backup` (if there is one) and starts `file` with a date header.
fn start_run_log(file: &Path, backup: &Path, date: Date) {
    if file.is_file() {
        let _ = fs::rename(file, backup);
    }
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "\n=== Run of {date} ===");
    }
}

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

impl Toolbox {
    /// One `log` event for the page. `proc::run` batches this: a step can produce a lot of output.
    /// The same text is appended to artifacts\log.txt, so the record outlives the window and any trimming of the pane.
    /// Every line but a command's own output starts with the local time.
    pub(crate) fn log(&self, text: &str, kind: &str) {
        let text = &*stamp(text, kind, OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc()).time());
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

    /// Called before each step. On the first step of an app run, the previous run's log.txt moves to log.1.txt (one
    /// rotation per run, so each file holds one run), and the new file is headed with the date, which the per-line
    /// times do not carry.
    pub(crate) fn rotate_log(&self) {
        static HEADED: Once = Once::new();
        HEADED.call_once(|| {
            let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
            start_run_log(&self.artifact(&["log.txt"]), &self.artifact(&["log.1.txt"]), now.date());
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_every_line_but_command_output() {
        let now = Time::from_hms(9, 5, 7).unwrap();
        assert_eq!(stamp("--- step download ---", "info", now), "[09:05:07] --- step download ---");
        assert_eq!(stamp("serving: (~47%)", "out", now), "serving: (~47%)");
    }

    #[test]
    fn a_new_run_moves_the_old_log_and_writes_the_date_header() {
        let dir = std::env::temp_dir().join(format!("dodge-log-{}", std::process::id()));
        let (file, backup) = (dir.join("log.txt"), dir.join("log.1.txt"));
        let _ = fs::remove_dir_all(&dir);
        let date = Date::from_calendar_date(2026, time::Month::December, 25).unwrap();
        start_run_log(&file, &backup, date);
        assert!(!backup.exists());
        assert!(fs::read_to_string(&file).unwrap().contains("=== Run of 2026-12-25 ==="));
        fs::write(&file, "first run\n").unwrap();
        start_run_log(&file, &backup, date);
        assert_eq!(fs::read_to_string(&backup).unwrap(), "first run\n");
        assert!(fs::read_to_string(&file).unwrap().contains("=== Run of 2026-12-25 ==="));
        let _ = fs::remove_dir_all(&dir);
    }
}
