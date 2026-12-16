use crate::model::{FileBlob, Side};
use std::io;
use std::path::{Path, PathBuf};

const KEEP: usize = 5;

/// Writes `files` to `root/<farm_id>/<cloud|phone>/<now_unix>/<rel_path>` and
/// prunes so the newest 5 timestamp dirs per (farm, side) remain.
pub fn backup_farm(
    root: &Path,
    side: Side,
    farm_id: &str,
    files: &[FileBlob],
    now_unix: i64,
) -> io::Result<PathBuf> {
    let side_dir = root.join(farm_id).join(match side {
        Side::Cloud => "cloud",
        Side::Phone => "phone",
    });
    let dir = side_dir.join(now_unix.to_string());
    for f in files {
        let dest = dir.join(&f.rel_path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, &f.bytes)?;
    }
    if files.is_empty() {
        std::fs::create_dir_all(&dir)?;
    }
    let mut stamps: Vec<(i64, PathBuf)> = std::fs::read_dir(&side_dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| Some((e.file_name().to_str()?.parse::<i64>().ok()?, e.path())))
        .collect();
    stamps.sort_by_key(|(t, _)| *t);
    let excess = stamps.len().saturating_sub(KEEP);
    for (_, p) in stamps.into_iter().take(excess) {
        std::fs::remove_dir_all(p)?;
    }
    Ok(dir)
}
