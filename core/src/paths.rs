use crate::model::{FarmSnapshot, FileMeta};
use std::collections::BTreeMap;

pub const CLOUD_SAVE_PREFIX: &str = "%WinAppDataRoaming%StardewValley/Saves/";

/// Cloud name -> `<farm>/<file>`. None if outside the prefix or not a valid farm rel path.
pub fn cloud_name_to_rel(name: &str) -> Option<String> {
    let rel = name.strip_prefix(CLOUD_SAVE_PREFIX)?;
    is_farm_rel(rel).then(|| rel.to_string())
}

/// True if `rel` is exactly `<farm>/<file>`: two segments, neither empty, `.` or
/// `..`, and a farm that doesn't start with `.` (FolderStore skips dot folders
/// and stages writes in `.sdvsync-tmp-*` / `.sdvsync-old-*`).
pub fn is_farm_rel(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() == 2
        && !parts[0].starts_with('.')
        && parts.iter().all(|p| !p.is_empty() && *p != "." && *p != "..")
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
