//! The LineageOS API call and the Target it produces: the build picked in step 1, read by every later step.
use crate::parse::{self, Release};
use crate::toolbox::Toolbox;
use crate::util::{err, lock, R};
use serde_json::{json, Value};
use std::path::PathBuf;

const API: &str = "https://download.lineageos.org/api/v2/devices";

/// The build picked in step 1, shared by the later steps.
pub struct Target {
    pub(crate) release: Release,
    pub(crate) date: String,
    pub(crate) dir: PathBuf,
    pub(crate) zip: PathBuf,
    pub(crate) pushed_at: Option<u64>, // phone clock (epoch seconds) when init_boot was pushed; patched images must be newer
}

impl Toolbox {
    /// Asks the API for the newest build (or the one dated `date`) and remembers it as the target.
    pub(crate) fn latest(&self, build: &str) -> R<Value> {
        let url = format!("{API}/{}/builds", self.s("device"));
        let api: Value =
            serde_json::from_reader(self.http.get(&url).call().map_err(err)?.into_body().into_reader()).map_err(err)?;
        let release = parse::pick_release(&api, build)?;
        let filename = release.rom.filename.clone();
        let (major, date) = parse::lineage_version(&filename).ok_or("Unexpected build filename in the API response.")?;
        let r = json!({ "filename": filename, "size": release.rom.size, "major": major });
        let t = Target {
            dir: self.artifact(&["builds", &format!("{major}-{date}")]),
            zip: self.artifact(&["lineage", &filename]),
            release,
            pushed_at: None,
            date,
        };
        *lock(&self.target) = Some(t);
        Ok(r)
    }
}
