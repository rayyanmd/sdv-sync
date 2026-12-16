use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A farm's fingerprint on each side at the last sync. The two differ when the
/// cloud keeps files the phone doesn't have (uploads never delete cloud files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FarmBase {
    pub phone: String,
    pub cloud: String,
}

/// farm_id -> base at last sync. A manifest that doesn't parse is an error.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncManifest {
    pub farms: BTreeMap<String, FarmBase>,
}

impl SyncManifest {
    pub fn load(path: &Path) -> Result<SyncManifest> {
        match std::fs::read(path) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SyncManifest::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}
