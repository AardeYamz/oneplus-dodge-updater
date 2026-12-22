//! The LineageOS API call and the Target it produces: the build picked in step 1, read by every later step.
use crate::parse::{self, Release};
use crate::toolbox::Toolbox;
use crate::util::{err, lock, R};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const API: &str = "https://download.lineageos.org/api/v2/devices";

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
    fn builds(&self) -> R<Value> {
        let url = format!("{API}/{}/builds", self.s("device"));
        serde_json::from_reader(self.http.get(&url).call().map_err(err)?.into_body().into_reader()).map_err(err)
    }

    pub(crate) fn list_builds(&self) -> R<Value> {
        let list = parse::list_builds(&self.builds()?);
        Ok(list.into_iter().map(|(date, filename, size)| json!({ "date": date, "filename": filename, "size": size })).collect())
    }

    /// `file` (a ROM zip already on disk) wins over `build`. It must be a nightly the API still lists, because the
    /// published SHA-256 and the matching recovery.img / init_boot.img come from there. Remembers the pick as the target.
    pub(crate) fn latest(&self, build: &str, file: &str) -> R<Value> {
        if !build.is_empty() && !parse::valid_build_date(build) {
            return Err(format!("'{build}' is not a build date (yyyyMMdd)."));
        }
        let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let wanted = if file.is_empty() {
            build.to_string()
        } else {
            parse::lineage_version(&name).ok_or_else(|| format!("'{name}' is not a LineageOS nightly zip name."))?.1
        };
        let release = parse::pick_release(&self.builds()?, &wanted)?;
        if !file.is_empty() && release.rom.filename != name {
            return Err(format!("The API lists {} for that date, not {name}.", release.rom.filename));
        }
        let filename = release.rom.filename.clone();
        let (major, date) = parse::lineage_version(&filename).ok_or("Unexpected build filename in the API response.")?;
        let r = json!({ "filename": filename, "size": release.rom.size, "major": major });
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
