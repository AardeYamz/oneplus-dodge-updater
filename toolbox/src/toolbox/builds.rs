//! The build API call and the Target it produces: the build picked in step 1, read by every later step.
use crate::parse::{self, Release};
use crate::toolbox::Toolbox;
use crate::util::{err, lock, R};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The build picked in step 1, shared by the later steps.
pub struct Target {
    pub(crate) release: Release,
    pub(crate) date: String,
    pub(crate) dir: PathBuf,
    pub(crate) zip: PathBuf,
    pub(crate) local_zip: bool, // the zip was chosen by hand: verify it, never remove or download over it
    pub(crate) pushed_at: Option<u64>, // phone clock (epoch seconds) when init_boot was pushed; patched images must be newer
}

impl Toolbox {
    /// The configured build API (a LineageOS v2 style response: a list of builds, each with `datetime` and `files`).
    fn builds(&self) -> R<Value> {
        let url = self.rom_api();
        serde_json::from_reader(self.http.get(&url).call().map_err(err)?.into_body().into_reader()).map_err(err)
    }

    /// The ROM zip pattern, refused early when it cannot yield a version and a date.
    fn pattern(&self) -> R<String> {
        let pattern = self.rom_pattern();
        if pattern.contains("{version}") && pattern.contains("{date}") {
            Ok(pattern)
        } else {
            Err(format!("The romZipPattern setting must contain {{version}} and {{date}}: '{pattern}'."))
        }
    }

    pub(crate) fn list_builds(&self) -> R<Value> {
        let pattern = self.pattern()?;
        let list = parse::list_builds(&self.builds()?, &pattern, &self.device());
        Ok(list.into_iter().map(|(date, filename, size)| json!({ "date": date, "filename": filename, "size": size })).collect())
    }

    /// `file` (a ROM zip already on disk) wins over `build`. It must be a build the API still lists, because the
    /// published SHA-256 and the matching recovery.img / init_boot.img come from there. Remembers the pick as the target.
    pub(crate) fn latest(&self, build: &str, file: &str) -> R<Value> {
        if !build.is_empty() && !parse::valid_build_date(build) {
            return Err(format!("'{build}' is not a build date (yyyyMMdd)."));
        }
        let (pattern, device, images) = (self.pattern()?, self.device(), self.rom_images());
        let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let wanted = if file.is_empty() {
            build.to_string()
        } else {
            let date = parse::rom_version(&pattern, &name, &device).map(|(_, date)| date);
            date.ok_or_else(|| format!("'{name}' does not match the ROM zip pattern ({pattern})."))?
        };
        let release = parse::pick_release(&self.builds()?, &wanted, &pattern, &device, &images)?;
        if !file.is_empty() && release.rom.filename != name {
            return Err(format!("The API lists {} for that date, not {name}.", release.rom.filename));
        }
        let filename = release.rom.filename.clone();
        let (version, date) = parse::rom_version(&pattern, &filename, &device).ok_or("Unexpected build filename in the API response.")?;
        let major = version.split('.').next().unwrap_or(&version).to_string();
        let r = json!({ "filename": filename, "size": release.rom.size, "version": version, "date": date });
        let t = Target {
            dir: self.artifact(&["builds", &format!("{major}-{date}")]),
            zip: if file.is_empty() { self.artifact(&["lineage", &filename]) } else { PathBuf::from(file) },
            local_zip: !file.is_empty(),
            release,
            pushed_at: None,
            date,
        };
        *lock(&self.target) = Some(t);
        Ok(r)
    }
}
