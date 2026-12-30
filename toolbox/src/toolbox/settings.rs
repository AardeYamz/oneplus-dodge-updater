//! The settings file and the paths derived from it: the app folder, the data root and artifacts\.
//! Defaults come from env vars, then `.env` (KEY=value lines, see .env.example), then settings.json over the top.
//! The defaults target the OnePlus 13 (dodge) on LineageOS; the device and every source are settings.
use super::Toolbox;
use crate::parse;
use crate::util::{lock, R};
use serde_json::{json, Map, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub(crate) const DEFAULT_DEVICE: &str = "dodge";
pub(crate) const DEFAULT_DEVICE_NAME: &str = "OnePlus 13";
pub(crate) const DEFAULT_ROM_NAME: &str = "LineageOS";
pub(crate) const DEFAULT_ROM_API: &str = "https://download.lineageos.org/api/v2/devices/{device}/builds";
pub(crate) const DEFAULT_ROM_PATTERN: &str = "lineage-{version}-{date}-*-signed.zip";
pub(crate) const DEFAULT_VERSION_PROP: &str = "ro.lineage.version";
pub(crate) const DEFAULT_ROM_IMAGES: &str = "recovery.img,init_boot.img,build-manifest.xml";
pub(crate) const DEFAULT_DEVICE_ALIASES: &str = parse::DODGE_ADB_DEVICES;
pub(crate) const DEFAULT_FASTBOOT_PRODUCTS: &str = parse::DODGE_FASTBOOT_PRODUCTS;
pub(crate) const DEFAULT_RECOVERY_SIZE: u64 = 104_857_600;
pub(crate) const DEFAULT_GAPPS: &str = r"artifacts\mindthegapps\MindTheGapps-17.0.0-arm64-20261006_111038.zip";
pub(crate) const DEFAULT_FOX_ZIP: &str = r"artifacts\orangefox\OrangeFox-R12.0_2-dodge.zip";
pub(crate) const DEFAULT_KSU_PACKAGE: &str = "com.rifsxd.ksunext";
pub(crate) const DEFAULT_KSU_PATCHED: &str = "kernelsu_next_patched_*.img";
pub(crate) const DEFAULT_KMI: &str = "android15-6.6";
pub(crate) const DEFAULT_SUSFS_RELEASES: &str = "https://api.github.com/repos/hot-YUser/OP13_AOSP_KernelSU_SUSFS/releases?per_page=30";

pub struct Settings {
    file: PathBuf,
    map: Mutex<Map<String, Value>>,
}

impl Settings {
    pub fn load() -> Self {
        let app_root = app_root();
        // Tiny .env reader (KEY=value lines) so the data location and sources can be set without editing code. Real
        // env vars win.
        let dotenv: Vec<(String, String)> =
            fs::read_to_string(app_root.join(".env")).unwrap_or_default().lines().filter_map(parse::env_line).collect();
        let var = |k: &str| std::env::var(k).ok().or_else(|| dotenv.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()));
        // Data root: where artifacts\ and platform-tools\ live (the app/repo folder unless DODGE_DATA_ROOT is set, e.g. in .env).
        let data_root = var("DODGE_DATA_ROOT").unwrap_or_else(|| app_root.display().to_string());
        let platform_tools =
            var("DODGE_PLATFORM_TOOLS").unwrap_or_else(|| Path::new(&data_root).join("platform-tools").display().to_string());
        // Every source has a default here, an env/.env override (the same keys the PowerShell script reads) and settings.json over the top.
        let or = |k: &str, d: &str| var(k).unwrap_or_else(|| d.to_string());
        let defaults = json!({
            "root": app_root.display().to_string(),
            "dataRoot": data_root,
            "platformTools": platform_tools,
            "device": or("DODGE_DEVICE", DEFAULT_DEVICE),
            "deviceName": or("DODGE_DEVICE_NAME", DEFAULT_DEVICE_NAME),
            "romName": or("DODGE_ROM_NAME", DEFAULT_ROM_NAME),
            "romApi": or("DODGE_ROM_API", DEFAULT_ROM_API),
            "romZipPattern": or("DODGE_ROM_PATTERN", DEFAULT_ROM_PATTERN),
            "versionProp": or("DODGE_VERSION_PROP", DEFAULT_VERSION_PROP),
            "romImages": or("DODGE_ROM_IMAGES", DEFAULT_ROM_IMAGES),
            "deviceAliases": or("DODGE_DEVICE_ALIASES", DEFAULT_DEVICE_ALIASES),
            "fastbootProducts": or("DODGE_FASTBOOT_PRODUCTS", DEFAULT_FASTBOOT_PRODUCTS),
            "recoverySize": or("DODGE_RECOVERY_SIZE", &DEFAULT_RECOVERY_SIZE.to_string()),
            "gapps": or("DODGE_GAPPS", DEFAULT_GAPPS),
            "foxZip": or("DODGE_FOX_ZIP", DEFAULT_FOX_ZIP),
            "susfsBoot": or("DODGE_SUSFS_BOOT", ""),
            "ksuPackage": or("DODGE_KSU_PACKAGE", DEFAULT_KSU_PACKAGE),
            "ksuApk": or("DODGE_KSU_APK", ""),
            "ksuPatched": or("DODGE_KSU_PATCHED", DEFAULT_KSU_PATCHED),
            "kmi": or("DODGE_KMI", DEFAULT_KMI),
            "susfsReleases": or("DODGE_SUSFS_RELEASES", DEFAULT_SUSFS_RELEASES),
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

/// Typed access to the device and source settings, each with a default when the field is empty.
impl Toolbox {
    pub(crate) fn s_or(&self, key: &str, default: &str) -> String {
        let v = self.s(key);
        if v.trim().is_empty() { default.to_string() } else { v.trim().to_string() }
    }

    pub(crate) fn device(&self) -> String {
        self.s_or("device", DEFAULT_DEVICE)
    }

    pub(crate) fn rom_name(&self) -> String {
        self.s_or("romName", DEFAULT_ROM_NAME)
    }

    /// Build list URL with `{device}` replaced by the device codename.
    pub(crate) fn rom_api(&self) -> String {
        self.s_or("romApi", DEFAULT_ROM_API).replace("{device}", &self.device())
    }

    pub(crate) fn rom_pattern(&self) -> String {
        self.s_or("romZipPattern", DEFAULT_ROM_PATTERN)
    }

    pub(crate) fn version_prop(&self) -> String {
        self.s_or("versionProp", DEFAULT_VERSION_PROP)
    }

    pub(crate) fn rom_images(&self) -> Vec<String> {
        let list = parse::list(&self.s("romImages"));
        if list.is_empty() { parse::list(DEFAULT_ROM_IMAGES) } else { list }
    }

    /// Adb and fastboot device names for this device; settings left at the dodge defaults follow a new codename.
    pub(crate) fn device_lists(&self) -> (Vec<String>, Vec<String>) {
        parse::device_lists(&self.device(), &self.s("deviceAliases"), &self.s("fastbootProducts"))
    }

    pub(crate) fn is_expected_device(&self, product: &str, fastboot: bool) -> bool {
        let (adb, fastboot_products) = self.device_lists();
        parse::device_allowed(product, fastboot, &adb, &fastboot_products)
    }

    /// Expected recovery.img size in bytes; 0 turns the check off.
    pub(crate) fn recovery_size(&self) -> R<u64> {
        let raw = self.s_or("recoverySize", &DEFAULT_RECOVERY_SIZE.to_string());
        raw.parse().map_err(|_| format!("recoverySize must be a byte count (or 0 to skip the check), not '{raw}'."))
    }

    pub(crate) fn kmi(&self) -> String {
        self.s_or("kmi", DEFAULT_KMI)
    }

    pub(crate) fn ksu_package(&self) -> String {
        self.s_or("ksuPackage", DEFAULT_KSU_PACKAGE)
    }

    pub(crate) fn ksu_patched(&self) -> String {
        self.s_or("ksuPatched", DEFAULT_KSU_PATCHED)
    }

    pub(crate) fn susfs_releases(&self) -> String {
        self.s_or("susfsReleases", DEFAULT_SUSFS_RELEASES)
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
