use crate::model::{FarmSnapshot, FileMeta};
use std::collections::BTreeMap;

pub const CLOUD_SAVE_PREFIX: &str = "%WinAppDataRoaming%StardewValley/Saves/";

/// Cloud name -> `<farm>/<file>`. None if outside the prefix or not exactly two segments.
pub fn cloud_name_to_rel(name: &str) -> Option<String> {
    let rel = name.strip_prefix(CLOUD_SAVE_PREFIX)?;
    let mut parts = rel.split('/');
    let (farm, file) = (parts.next()?, parts.next()?);
    if parts.next().is_some() || farm.is_empty() || file.is_empty() {
        return None;
    }
    Some(rel.to_string())
}

pub fn rel_to_cloud_name(rel: &str) -> String {
    format!("{CLOUD_SAVE_PREFIX}{rel}")
}

pub fn group_by_farm(files: Vec<FileMeta>) -> Vec<FarmSnapshot> {
    let mut map: BTreeMap<String, Vec<FileMeta>> = BTreeMap::new();
    for f in files {
        let farm = f.rel_path.split('/').next().unwrap_or("").to_string();
        map.entry(farm).or_default().push(f);
    }
    map.into_iter().map(|(farm_id, files)| FarmSnapshot { farm_id, files }).collect()
}
