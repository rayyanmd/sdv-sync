//! `SyncEngine`: scans both sides, plans, and carries out downloads/uploads
//! with version check, backups and manifest bookkeeping.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use crate::backup::backup_farm;
use crate::cloud::steam::SteamCloud;
use crate::cloud::{CloudBackend, CloudError, CloudFile, sha1_bytes, to_hex};
use crate::manifest::SyncManifest;
use crate::model::{FarmSnapshot, FileBlob, FileMeta, Resolution, Side};
use crate::paths::{cloud_name_to_rel, group_by_farm, is_farm_rel, rel_to_cloud_name};
use crate::plan::{Action, fingerprint, plan};
use crate::savegame::{read_game_version, read_top_level_text, version_newer};
use crate::store::{LocalStore, StoreError};

const SAVE_GAME_INFO: &str = "SaveGameInfo";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FarmStatus {
    pub farm_id: String,
    /// The farmer's `<name>` from SaveGameInfo (phone copy, else cloud copy).
    pub farm_name: Option<String>,
    pub action: Action,
    pub cloud_version: Option<String>,
    pub phone_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum SyncError {
    /// The game is running; close it first.
    GameRunning,
    /// The cloud save was written by a newer game than the target can load.
    SaveTooNew { farm_id: String, save: String, game: String },
    Cloud { e: CloudError },
    /// Phone store errors, and local I/O on the manifest or backups (as `Io`).
    Store { e: StoreError },
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::GameRunning => write!(f, "close the game before syncing"),
            SyncError::SaveTooNew { farm_id, save, game } => {
                write!(f, "{farm_id} was saved by game {save}, newer than {game}")
            }
            SyncError::Cloud { e } => e.fmt(f),
            SyncError::Store { e } => e.fmt(f),
        }
    }
}

impl std::error::Error for SyncError {}

impl From<CloudError> for SyncError {
    fn from(e: CloudError) -> Self {
        SyncError::Cloud { e }
    }
}

impl From<StoreError> for SyncError {
    fn from(e: StoreError) -> Self {
        SyncError::Store { e }
    }
}

fn io_err(what: &str, e: impl std::fmt::Display) -> SyncError {
    SyncError::Store { e: StoreError::Io { msg: format!("{what}: {e}") } }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncReport {
    pub uploaded: Vec<String>,
    pub downloaded: Vec<String>,
    pub skipped_conflicts: Vec<String>,
}

#[derive(uniffi::Object)]
pub struct SyncEngine {
    cloud: Arc<dyn CloudBackend>,
    store: Box<dyn LocalStore>,
    manifest_path: PathBuf,
    backup_dir: PathBuf,
    target_game_version: Option<String>,
    /// Serialises `sync` calls so two runs never interleave writes.
    running: tokio::sync::Mutex<()>,
}

/// Both sides as seen at the start of a preview/sync.
struct Scan {
    /// farm -> its valid local rel paths.
    local: BTreeMap<String, Vec<String>>,
    /// farm -> local SaveGameInfo bytes (kept from hashing).
    local_info: BTreeMap<String, Vec<u8>>,
    /// farm -> (rel path, cloud file), sorted by rel path.
    cloud: BTreeMap<String, Vec<(String, CloudFile)>>,
    /// farm -> fingerprint of the local copy.
    local_fp: BTreeMap<String, String>,
    actions: BTreeMap<String, Action>,
    manifest: SyncManifest,
}

fn farm_of(rel: &str) -> &str {
    rel.split('/').next().unwrap_or("")
}

fn is_info(rel: &str) -> bool {
    rel.split('/').nth(1) == Some(SAVE_GAME_INFO)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn snapshot_of(farm_id: &str, blobs: &[FileBlob]) -> FarmSnapshot {
    FarmSnapshot {
        farm_id: farm_id.to_string(),
        files: blobs
            .iter()
            .map(|b| FileMeta {
                rel_path: b.rel_path.clone(),
                sha1_hex: to_hex(&sha1_bytes(&b.bytes)),
                size: b.bytes.len() as u64,
            })
            .collect(),
    }
}

#[uniffi::export]
impl SyncEngine {
    #[uniffi::constructor]
    pub fn new(
        cloud: Arc<SteamCloud>,
        store: Box<dyn LocalStore>,
        manifest_path: String,
        backup_dir: String,
        target_game_version: Option<String>,
    ) -> Arc<Self> {
        Self::with_backend(cloud, store, manifest_path, backup_dir, target_game_version)
    }

    /// What `sync` would do for each farm, with names and game versions.
    #[uniffi::method(async_runtime = "tokio")]
    pub async fn preview(&self) -> Result<Vec<FarmStatus>, SyncError> {
        let scan = self.scan().await?;
        let mut out = Vec::new();
        for (farm, action) in &scan.actions {
            let phone_info = scan.local_info.get(farm);
            let cloud_info = self.cloud_info(&scan, farm, phone_info).await?;
            let name = |b: Option<&Vec<u8>>| b.and_then(|b| read_top_level_text(b, "name"));
            out.push(FarmStatus {
                farm_id: farm.clone(),
                farm_name: name(phone_info).or_else(|| name(cloud_info.as_ref())),
                action: *action,
                cloud_version: cloud_info.as_deref().and_then(read_game_version),
                phone_version: phone_info.and_then(|b| read_game_version(b)),
            });
        }
        Ok(out)
    }

    /// Carry out the plan. Conflicts follow `resolutions` (farm id -> choice) or
    /// are skipped. Each finished farm is recorded in the manifest immediately, so
    /// on error the farms already done stay recorded.
    #[uniffi::method(async_runtime = "tokio")]
    pub async fn sync(&self, resolutions: HashMap<String, Resolution>) -> Result<SyncReport, SyncError> {
        let _guard = self.running.lock().await;
        if self.store.is_game_running() == Some(true) {
            return Err(SyncError::GameRunning);
        }
        let mut scan = self.scan().await?;
        let mut report = SyncReport { uploaded: vec![], downloaded: vec![], skipped_conflicts: vec![] };
        let actions = std::mem::take(&mut scan.actions);
        for (farm, action) in actions {
            let action = match (action, resolutions.get(&farm)) {
                (Action::Conflict, Some(Resolution::KeepCloud)) => Action::Download,
                (Action::Conflict, Some(Resolution::KeepPhone)) => Action::Upload,
                (a, _) => a,
            };
            match action {
                // Identical on both sides: make that the base (first run, or a
                // batch that committed but reported an error) so a later
                // one-sided change is not mistaken for a conflict.
                Action::InSync => self.record_in_sync(&mut scan, &farm)?,
                Action::Conflict => report.skipped_conflicts.push(farm),
                Action::Download => {
                    self.download_farm(&mut scan, &farm).await?;
                    report.downloaded.push(farm);
                }
                Action::Upload => {
                    self.upload_farm(&mut scan, &farm).await?;
                    report.uploaded.push(farm);
                }
            }
        }
        Ok(report)
    }
}

impl SyncEngine {
    /// Like `new`, for any `CloudBackend` (tests use `FakeCloud`). Rust only.
    pub fn with_backend(
        cloud: Arc<dyn CloudBackend>,
        store: Box<dyn LocalStore>,
        manifest_path: String,
        backup_dir: String,
        target_game_version: Option<String>,
    ) -> Arc<Self> {
        Arc::new(SyncEngine {
            cloud,
            store,
            manifest_path: manifest_path.into(),
            backup_dir: backup_dir.into(),
            target_game_version,
            running: tokio::sync::Mutex::new(()),
        })
    }

    async fn scan(&self) -> Result<Scan, SyncError> {
        let manifest =
            SyncManifest::load(&self.manifest_path).map_err(|e| io_err("load manifest", e))?;

        // Local: only `<farm>/<file>` paths; hash by reading.
        let mut local: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut local_info = BTreeMap::new();
        let mut local_meta = Vec::new();
        let mut rels: Vec<String> = self.store.list_files()?.into_iter().filter(|r| is_farm_rel(r)).collect();
        rels.sort();
        rels.dedup();
        for rel in rels {
            let bytes = self.store.read(rel.clone())?;
            let farm = farm_of(&rel).to_string();
            local_meta.push(FileMeta {
                rel_path: rel.clone(),
                sha1_hex: to_hex(&sha1_bytes(&bytes)),
                size: bytes.len() as u64,
            });
            if is_info(&rel) {
                local_info.insert(farm.clone(), bytes);
            }
            local.entry(farm).or_default().push(rel);
        }

        // Cloud: listing hashes; names outside the saves layout are ignored.
        let mut cloud: BTreeMap<String, Vec<(String, CloudFile)>> = BTreeMap::new();
        let mut cloud_meta = Vec::new();
        for f in self.cloud.list().await? {
            let Some(rel) = cloud_name_to_rel(&f.name) else { continue };
            cloud_meta.push(FileMeta { rel_path: rel.clone(), sha1_hex: f.sha1_hex.to_ascii_lowercase(), size: f.size });
            cloud.entry(farm_of(&rel).to_string()).or_default().push((rel, f));
        }
        for files in cloud.values_mut() {
            files.sort_by(|a, b| a.0.cmp(&b.0));
        }

        let local_snaps = group_by_farm(local_meta);
        let local_fp = local_snaps.iter().map(|f| (f.farm_id.clone(), fingerprint(f))).collect();
        let actions = plan(&local_snaps, &group_by_farm(cloud_meta), &manifest);
        Ok(Scan { local, local_info, cloud, local_fp, actions, manifest })
    }

    /// Cloud SaveGameInfo bytes for preview: reuses the phone copy when the
    /// hashes match, otherwise downloads just that file.
    async fn cloud_info(
        &self,
        scan: &Scan,
        farm: &str,
        phone_info: Option<&Vec<u8>>,
    ) -> Result<Option<Vec<u8>>, SyncError> {
        let Some((_, f)) = scan.cloud.get(farm).and_then(|v| v.iter().find(|(rel, _)| is_info(rel))) else {
            return Ok(None);
        };
        if let Some(p) = phone_info.filter(|p| to_hex(&sha1_bytes(p)).eq_ignore_ascii_case(&f.sha1_hex)) {
            return Ok(Some(p.clone()));
        }
        Ok(Some(self.cloud.download(&f.name).await?))
    }

    /// Download every cloud file of `farm` into memory, checking each hash
    /// against the listing.
    async fn fetch_cloud_farm(&self, scan: &Scan, farm: &str) -> Result<Vec<FileBlob>, SyncError> {
        let mut blobs = Vec::new();
        for (rel, f) in scan.cloud.get(farm).into_iter().flatten() {
            let bytes = self.cloud.download(&f.name).await?;
            let got = to_hex(&sha1_bytes(&bytes));
            if !got.eq_ignore_ascii_case(&f.sha1_hex) {
                return Err(CloudError::Protocol {
                    msg: format!("{} downloaded with sha1 {got}, listing says {}", f.name, f.sha1_hex),
                }
                .into());
            }
            blobs.push(FileBlob { rel_path: rel.clone(), bytes, mtime_unix: f.timestamp });
        }
        Ok(blobs)
    }

    fn read_local_farm(&self, scan: &Scan, farm: &str, mtime_unix: i64) -> Result<Vec<FileBlob>, SyncError> {
        scan.local
            .get(farm)
            .into_iter()
            .flatten()
            .map(|rel| Ok(FileBlob { rel_path: rel.clone(), bytes: self.store.read(rel.clone())?, mtime_unix }))
            .collect()
    }

    fn backup(&self, side: Side, farm: &str, blobs: &[FileBlob]) -> Result<(), SyncError> {
        backup_farm(&self.backup_dir, side, farm, blobs, now_unix())
            .map(|_| ())
            .map_err(|e| io_err("backup", e))
    }

    fn record(&self, scan: &mut Scan, farm: &str, blobs: &[FileBlob]) -> Result<(), SyncError> {
        scan.manifest.farms.insert(farm.to_string(), fingerprint(&snapshot_of(farm, blobs)));
        scan.manifest.save(&self.manifest_path).map_err(|e| io_err("save manifest", e))
    }

    fn record_in_sync(&self, scan: &mut Scan, farm: &str) -> Result<(), SyncError> {
        let Some(fp) = scan.local_fp.get(farm).cloned() else { return Ok(()) };
        if scan.manifest.farms.get(farm) == Some(&fp) {
            return Ok(());
        }
        scan.manifest.farms.insert(farm.to_string(), fp);
        scan.manifest.save(&self.manifest_path).map_err(|e| io_err("save manifest", e))
    }

    async fn download_farm(&self, scan: &mut Scan, farm: &str) -> Result<(), SyncError> {
        let blobs = self.fetch_cloud_farm(scan, farm).await?;
        if let Some(game) = &self.target_game_version {
            let save = blobs.iter().find(|b| is_info(&b.rel_path)).and_then(|b| read_game_version(&b.bytes));
            if let Some(save) = save.filter(|s| version_newer(s, game)) {
                return Err(SyncError::SaveTooNew { farm_id: farm.to_string(), save, game: game.clone() });
            }
        }
        if scan.local.contains_key(farm) {
            let phone = self.read_local_farm(scan, farm, 0)?;
            self.backup(Side::Phone, farm, &phone)?;
        }
        self.store.write_farm_atomic(farm.to_string(), blobs.clone())?;
        self.record(scan, farm, &blobs)
    }

    async fn upload_farm(&self, scan: &mut Scan, farm: &str) -> Result<(), SyncError> {
        let blobs = self.read_local_farm(scan, farm, now_unix())?;
        if scan.cloud.contains_key(farm) {
            let cloud = self.fetch_cloud_farm(scan, farm).await?;
            self.backup(Side::Cloud, farm, &cloud)?;
        }
        let batch = blobs.iter().map(|b| (rel_to_cloud_name(&b.rel_path), b.clone())).collect();
        self.cloud.upload_batch(batch).await?;
        self.record(scan, farm, &blobs)
    }
}
