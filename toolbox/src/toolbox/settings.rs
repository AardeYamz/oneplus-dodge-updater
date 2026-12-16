//! The settings file and the paths derived from it: the app folder, the data root and artifacts\.
//! Defaults come from env vars, then `.env` (KEY=value lines, see .env.example), then settings.json over the top.
use crate::parse;
use crate::util::lock;
use serde_json::{json, Map, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub struct Settings {
    file: PathBuf,
    map: Mutex<Map<String, Value>>,
}

impl Settings {
    pub fn load() -> Self {
        let app_root = app_root();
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
            "susfsBoot": "",
            "kmi": "android15-6.6",
            "dryRun": "false",
        });
        let mut settings = defaults.as_object().unwrap().clone();
        let (file, saved) = settings_paths();
        if let Some(Value::Object(m)) = saved.iter().find_map(|f| serde_json::from_slice(&fs::read(f).ok()?).ok()) {
            settings.extend(m);
        }
        Self { file, map: Mutex::new(settings) }
    }

    pub fn value(&self) -> Value {
        Value::Object(lock(&self.map).clone())
    }

    pub fn set(&self, s: Map<String, Value>) -> Value {
        let mut cur = lock(&self.map);
        cur.extend(s);
        if let Some(dir) = self.file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&self.file, serde_json::to_string_pretty(&*cur).unwrap_or_default());
        Value::Object(cur.clone())
    }

    pub fn get(&self, key: &str) -> String {
        match lock(&self.map).get(key) {
            Some(Value::String(v)) => v.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }
    }

    pub fn abs(&self, p: &str) -> PathBuf {
        if Path::new(p).is_absolute() { PathBuf::from(p) } else { Path::new(&self.get("dataRoot")).join(p) }
    }

    /// Downloads and flash images live under artifacts\.
    pub fn artifact(&self, parts: &[&str]) -> PathBuf {
        let mut p = self.abs("artifacts");
        p.extend(parts);
        p
    }
}

/// App/repo folder (holds scripts\): one up from toolbox\ in a dev build, next to the exe in a release build.
fn app_root() -> PathBuf {
    if cfg!(debug_assertions) {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
    } else {
        std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
    }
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
