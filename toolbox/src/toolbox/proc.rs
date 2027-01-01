//! Running adb/fastboot: one child at a time, its output streamed to the page, and Cancel able to kill it.
use crate::toolbox::Toolbox;
use crate::util::{decode, file_name, lock, R};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{atomic::Ordering::SeqCst, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::Emitter;

/// Exit code (None when the process was killed or could not report one) and all of its output.
pub struct Out {
    pub code: Option<i32>,
    pub out: String,
}

/// How often the collector wakes while a child is silent.
const POLL: Duration = Duration::from_millis(100);
/// Read size per pipe: bigger reads mean fewer channel sends and fewer character boundaries to stitch.
const READ_BUF: usize = 64 * 1024;
/// Log events are coalesced into one event per this much time, or this much text, whichever comes first.
const LOG_FLUSH: Duration = Duration::from_millis(50);
const LOG_FLUSH_BYTES: usize = 16 * 1024;
/// Once the child has exited, stop reading a pipe it left open (a daemon it started inherited it) after this long.
const PIPE_DRAIN: Duration = Duration::from_millis(500);
// The UI offers to stop a command that looks stuck. A flash normally takes seconds, so it is timed from its start. A sideload
// takes minutes and sits silent near 47% while the phone installs, so it is timed from its last output.
const FLASH_STALL: Duration = Duration::from_secs(30);
const SIDELOAD_STALL: Duration = Duration::from_secs(150); // stopped partway through the transfer
const INSTALL_STALL: Duration = Duration::from_secs(360); // the pause near 47%: a ROM install has been silent for 160 s
/// From this percentage on, silence means the phone is installing what it has read.
const INSTALL_PCT: u64 = 45;
const STALL_AGAIN: Duration = Duration::from_secs(120); // after "Keep waiting" on either prompt
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl Toolbox {
    /// adb/fastboot from the chosen platform-tools folder. There is no PATH fallback: an old adb on PATH (1.0.39) fails
    /// on 3 GB sideloads, so a missing tool is an error that names the folder.
    pub(crate) fn tool(&self, name: &str) -> R<PathBuf> {
        let dir = self.s("platformTools");
        let exe = Path::new(&dir).join(if cfg!(windows) { format!("{name}.exe") } else { name.into() });
        if exe.is_file() {
            Ok(exe)
        } else {
            Err(format!("{name} not found in platformTools ({dir}). Point platformTools at the Android SDK Platform-Tools folder."))
        }
    }

    /// Run a command and stream its output to the log (unless quiet).
    pub(crate) fn run(&self, cmd: &Path, args: &[&str], quiet: bool) -> Out {
        if !quiet {
            let base = cmd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.log(&format!("> {base} {}", args.join(" ")), "cmd");
        }
        if self.dry_run() {
            self.log("(dry run: the command was not started)", "info");
            return Out { code: Some(0), out: String::new() };
        }
        let mut c = Command::new(cmd);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, CREATE_NO_WINDOW); // CREATE_NO_WINDOW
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
                let mut buf = vec![0u8; READ_BUF];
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
        if quiet { local = Some(child) } else { *lock(&self.running) = Some(child) }
        let mut with_child = |f: &mut dyn FnMut(&mut Child)| {
            if quiet {
                if let Some(c) = local.as_mut() {
                    f(c);
                }
            } else if let Some(c) = lock(&self.running).as_mut() {
                f(c);
            }
        };

        let mut out = String::new();
        let mut carry: Vec<u8> = Vec::new(); // an unfinished UTF-8 character left over from the last chunk
        let mut pending = String::new(); // log text not yet sent to the page
        let mut last_flush = Instant::now();
        let mut exited_at: Option<Instant> = None;
        let watch = args.first().copied().filter(|a| !quiet && matches!(*a, "flash" | "sideload"));
        let started = Instant::now();
        let (mut last_output, mut longest_silence) = (started, Duration::ZERO);
        let mut stall = Stall::new(watch == Some("flash"), started);
        loop {
            if let Some(kind) = watch.filter(|_| exited_at.is_none()) {
                if let Some(secs) = stall.due(Instant::now()) {
                    let _ = self.app.emit("stall", json!({ "kind": kind, "secs": secs, "pct": stall.pct }));
                }
            }
            let chunk = match rx.recv_timeout(POLL) {
                Ok(chunk) => Some(chunk),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    match exited_at {
                        // Exited but a pipe is still open (a daemon it started inherited it): stop reading after a moment.
                        Some(t) if t.elapsed() > PIPE_DRAIN => break,
                        Some(_) => {}
                        None => with_child(&mut |c| {
                            if matches!(c.try_wait(), Ok(Some(_))) {
                                exited_at = Some(Instant::now());
                            }
                        }),
                    }
                    None
                }
            };
            if let Some(chunk) = chunk {
                let text = decode(&mut carry, &chunk);
                out.push_str(&text);
                pending.push_str(&text);
                longest_silence = longest_silence.max(last_output.elapsed());
                last_output = Instant::now();
                if watch == Some("sideload") {
                    let done = stall.heard(&text, Instant::now());
                    let _ = self.app.emit("stall", Value::Null); // it moved again
                    // `adb sideload` prints "serving: 'x.zip' (~47%)"; show that instead of an empty bar.
                    if let Some(done) = done {
                        let label = args.last().map(|a| file_name(Path::new(a))).unwrap_or_default();
                        self.progress(json!({ "label": label, "done": done, "total": 100, "percent": true }));
                    }
                }
            }
            // One IPC event per 50 ms or 16 KiB instead of one per read: adb/fastboot can print enough for the
            // WebView to spend more time on log nodes than the step takes.
            if !quiet && !pending.is_empty() && (pending.len() >= LOG_FLUSH_BYTES || last_flush.elapsed() >= LOG_FLUSH) {
                self.log(&pending, "out");
                pending.clear();
                last_flush = Instant::now();
            }
        }
        // An unfinished character, then whatever the last flush held back.
        if !carry.is_empty() {
            let tail = String::from_utf8_lossy(&carry);
            out.push_str(&tail);
            if !quiet {
                pending.push_str(&tail);
            }
        }
        if !pending.is_empty() {
            self.log(&pending, "out");
        }
        let child = if quiet { local } else { lock(&self.running).take() };
        let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
        if let Some(kind) = watch {
            let _ = self.app.emit("stall", Value::Null); // closes the prompt if it is still open
            if kind == "sideload" {
                self.progress(Value::Null);
            }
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

    /// Log how long something took and append it to artifacts\timings.csv, which is what the stall delays are tuned from.
    pub(crate) fn record(&self, what: &str, took: Duration, silence: Option<Duration>, code: Option<i32>) {
        let secs = |d: Duration| format!("{:.1}", d.as_secs_f64());
        let silence = silence.map(secs).unwrap_or_default();
        let note = if silence.is_empty() { String::new() } else { format!(" (longest silence {silence}s)") };
        self.log(&format!("{what} took {}s{note}", secs(took)), "info");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let code = code.map(|c| c.to_string()).unwrap_or_default();
        let row = csv_row(now, what, &secs(took), &silence, &code);
        if let Err(e) = append_row(&self.artifact(&["timings.csv"]), &row) {
            self.log(&format!("Could not write timings.csv: {e}"), "err");
        }
    }

    pub(crate) fn adb(&self, args: &[&str], quiet: bool) -> Out {
        self.tool_run("adb", args, quiet)
    }

    pub(crate) fn fastboot(&self, args: &[&str], quiet: bool) -> Out {
        self.tool_run("fastboot", args, quiet)
    }

    /// Runs adb or fastboot. A missing tool is logged and comes back as a failed Out whose text says why.
    fn tool_run(&self, name: &str, args: &[&str], quiet: bool) -> Out {
        match self.tool(name) {
            Ok(exe) => self.run(&exe, args, quiet),
            Err(e) => {
                self.log(&e, "err");
                Out { code: None, out: e }
            }
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, SeqCst);
        if let Some(c) = lock(&self.running).as_mut() {
            let _ = c.kill();
        }
    }

    pub(crate) fn check_cancel(&self) -> R<()> {
        if self.cancelled.load(SeqCst) { Err("Cancelled.".into()) } else { Ok(()) }
    }

    /// Sleep, but wake early on Cancel.
    pub(crate) fn sleep(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end && !self.cancelled.load(SeqCst) {
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The last `NN%` in `text`: what `adb sideload` prints while it sends. `None` when there is no percentage.
fn percent(text: &str) -> Option<u64> {
    let end = text.rfind('%')?;
    let digits: String = text[..end].trim_end().chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    digits.parse().ok().filter(|p| *p <= 100)
}

/// How long a sideload may stay silent before the page asks whether it is stuck.
fn sideload_stall(pct: Option<u64>) -> Duration {
    if pct.is_some_and(|p| p >= INSTALL_PCT) { INSTALL_STALL } else { SIDELOAD_STALL }
}

/// When a flash or sideload has been silent long enough to ask about it.
struct Stall {
    since: Instant, // a flash: its start; a sideload: its last output
    warn_after: Duration,
    pct: Option<u64>, // the last percentage adb sideload printed
}

impl Stall {
    fn new(flash: bool, now: Instant) -> Self {
        Self { since: now, warn_after: if flash { FLASH_STALL } else { SIDELOAD_STALL }, pct: None }
    }

    /// A sideload printed `text`: the clock restarts. Returns the percentage in it, if any.
    fn heard(&mut self, text: &str, now: Instant) -> Option<u64> {
        let done = percent(text);
        self.since = now;
        self.pct = done.or(self.pct);
        self.warn_after = sideload_stall(self.pct);
        done
    }

    /// The seconds of silence, once it is time to ask; then not again for `STALL_AGAIN`.
    fn due(&mut self, now: Instant) -> Option<u64> {
        let quiet = now.duration_since(self.since);
        (quiet >= self.warn_after).then(|| {
            self.warn_after = quiet + STALL_AGAIN;
            quiet.as_secs()
        })
    }
}

/// One timings.csv line. The action is quoted, so its own double quotes become single ones.
fn csv_row(now: u64, what: &str, took: &str, silence: &str, code: &str) -> String {
    format!("{now},\"{}\",{took},{silence},{code}\n", what.replace('"', "'"))
}

/// Append a row to the timings CSV, writing the header first if the file is new.
fn append_row(file: &Path, row: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let new = !file.exists();
    let mut f = fs::OpenOptions::new().create(true).append(true).open(file)?;
    if new {
        f.write_all(b"unix_time,action,seconds,longest_silence_seconds,exit_code\n")?;
    }
    f.write_all(row.as_bytes())
}


/// Turn a finished child into its output, or an error naming the exit code and the last line it printed (the log has
/// the rest, but the step's error line is what the user reads).
pub fn must(r: Out) -> R<String> {
    if r.code == Some(0) {
        return Ok(r.out);
    }
    let why = match r.code {
        Some(code) => format!("Command failed (exit {code})."),
        None => "Command failed (killed, or it reported no exit code).".to_string(),
    };
    match r.out.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        Some(last) => Err(format!("{why} Last output: {last}")),
        None => Err(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_percentage_from_sideload_output() {
        assert_eq!(percent("serving: 'x.zip'  (~47%)"), Some(47));
        assert_eq!(percent("47%"), Some(47));
        assert_eq!(percent("(~100%)"), Some(100));
        assert_eq!(percent("Total xfer: 1.00x\n"), None);
        assert_eq!(percent("(~250%)"), None);
    }

    #[test]
    fn the_install_pause_gets_longer_before_a_warning() {
        assert_eq!(sideload_stall(None), SIDELOAD_STALL);
        assert_eq!(sideload_stall(Some(20)), SIDELOAD_STALL);
        assert_eq!(sideload_stall(Some(47)), INSTALL_STALL);
    }

    #[test]
    fn a_silent_flash_is_asked_about_then_left_for_a_while() {
        let start = Instant::now();
        let mut stall = Stall::new(true, start);
        assert_eq!(stall.due(start), None);
        assert_eq!(stall.due(start + FLASH_STALL), Some(FLASH_STALL.as_secs()));
        assert_eq!(stall.due(start + FLASH_STALL), None);
        assert!(stall.due(start + FLASH_STALL + STALL_AGAIN).is_some());
    }

    #[test]
    fn sideload_output_restarts_the_clock_and_keeps_the_last_percentage() {
        let start = Instant::now();
        let mut stall = Stall::new(false, start);
        let later = start + SIDELOAD_STALL;
        assert_eq!(stall.heard("(~47%)", later), Some(47));
        assert_eq!(stall.heard("Total xfer: 1.00x", later), None);
        assert_eq!(stall.pct, Some(47));
        assert_eq!(stall.due(later + SIDELOAD_STALL), None); // installing
        assert_eq!(stall.due(later + INSTALL_STALL), Some(INSTALL_STALL.as_secs()));
    }

    #[test]
    fn csv_row_keeps_quotes_and_commas_inside_one_field() {
        assert_eq!(csv_row(1, "adb shell \"a,b\"", "2.0", "", "0"), "1,\"adb shell 'a,b'\",2.0,,0\n");
    }

    #[test]
    fn timings_csv_gets_one_header_and_one_row_per_call() {
        let file = std::env::temp_dir().join(format!("dodge-timings-{}.csv", std::process::id()));
        let _ = fs::remove_file(&file);
        append_row(&file, "1,\"fastboot flash recovery recovery.img\",2.0,,0\n").unwrap();
        append_row(&file, "2,\"adb sideload x.zip\",3.0,1.5,1\n").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text.matches("unix_time,action,seconds,longest_silence_seconds,exit_code").count(), 1);
        assert_eq!(text.lines().count(), 3);
        let _ = fs::remove_file(&file);
    }
}
