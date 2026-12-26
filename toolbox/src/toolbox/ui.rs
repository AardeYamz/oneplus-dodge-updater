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
use time::{OffsetDateTime, Time};

/// `[HH:MM:SS] text`. Command output (`out`) arrives in chunks that split lines, so it is left as it is.
fn stamp<'a>(text: &'a str, kind: &str, now: Time) -> Cow<'a, str> {
    if kind == "out" {
        return text.into();
    }
    format!("[{:02}:{:02}:{:02}] {text}", now.hour(), now.minute(), now.second()).into()
}

/// The local time, or UTC where the offset cannot be read.
fn now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

/// Moves the previous run's log.txt in `dir` to log.1.txt (if there is one) and starts a new one with a date header.
fn start_run_log(dir: &Path) {
    let file = dir.join("log.txt");
    if file.is_file() {
        let _ = fs::rename(&file, dir.join("log.1.txt"));
    }
    let _ = fs::create_dir_all(dir);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = writeln!(f, "\n=== Run of {} ===", now().date());
    }
}

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

impl Toolbox {
    /// One `log` event for the page. `proc::run` batches this: a step can produce a lot of output.
    /// The same text is appended to artifacts\log.txt, so the record outlives the window and any trimming of the pane.
    /// Every line but a command's own output starts with the local time.
    pub(crate) fn log(&self, text: &str, kind: &str) {
        let text = &*stamp(text, kind, now().time());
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
        HEADED.call_once(|| start_run_log(&self.artifact(&[])));
    }

    pub(crate) fn progress(&self, p: Value) {
        let _ = self.app.emit("progress", p);
    }

    pub fn open_root(&self) {
        let dir = self.s("dataRoot");
        let opener = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
        let _ = Command::new(opener).arg(dir).spawn();
    }

    /// Hand off to the original PowerShell script in its own console window, with the Toolbox's device and source
    /// settings passed as the environment variables the script (and `.env`) reads.
    pub fn run_script(&self) {
        let root = PathBuf::from(self.s("root"));
        let script = root.join("scripts").join("update-lineage.ps1");
        let mut c = Command::new("cmd.exe");
        // Bypass: the script is a local, unsigned file, which the default execution policy refuses to run.
        // The path is always quoted: cmd.exe would otherwise read a `&`, `|` or `^` in it as part of the command line.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::raw_arg(&mut c, script_command(&script));
        #[cfg(not(windows))]
        c.arg(script_command(&script));
        let (aliases, fastboot) = self.device_lists();
        let env = [
            ("DODGE_DATA_ROOT", self.s("dataRoot")),
            ("DODGE_DEVICE", self.device()),
            ("DODGE_ROM_NAME", self.rom_name()),
            ("DODGE_ROM_API", self.rom_api()),
            ("DODGE_ROM_PATTERN", self.rom_pattern()),
            ("DODGE_VERSION_PROP", self.version_prop()),
            ("DODGE_ROM_IMAGES", self.rom_images().join(",")),
            ("DODGE_DEVICE_ALIASES", aliases.join(",")),
            ("DODGE_FASTBOOT_PRODUCTS", fastboot.join(",")),
            ("DODGE_RECOVERY_SIZE", self.s("recoverySize")),
            ("DODGE_GAPPS", self.s_or("gapps", super::settings::DEFAULT_GAPPS)),
            ("DODGE_FOX_ZIP", self.s_or("foxZip", super::settings::DEFAULT_FOX_ZIP)),
            ("DODGE_KSU_PACKAGE", self.ksu_package()),
            ("DODGE_KSU_PATCHED", self.ksu_patched()),
            ("DODGE_KMI", self.kmi()),
        ];
        c.current_dir(&root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).envs(env);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, DETACHED_PROCESS);
        let _ = c.spawn();
    }
}

/// The cmd.exe arguments that open `script` in a new PowerShell window. A Windows path cannot contain `"`.
fn script_command(script: &Path) -> String {
    format!("/d /c start \"\" powershell -NoExit -ExecutionPolicy Bypass -File \"{}\"", script.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_path_is_quoted_for_cmd() {
        assert!(script_command(Path::new("C:\\a&b\\s.ps1")).ends_with("-File \"C:\\a&b\\s.ps1\""));
    }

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
        start_run_log(&dir);
        assert!(!backup.exists());
        assert!(fs::read_to_string(&file).unwrap().contains("=== Run of "));
        fs::write(&file, "first run\n").unwrap();
        start_run_log(&dir);
        assert_eq!(fs::read_to_string(&backup).unwrap(), "first run\n");
        assert!(fs::read_to_string(&file).unwrap().contains("=== Run of "));
        let _ = fs::remove_dir_all(&dir);
    }
}
