//! `SyncEngine`: scans both sides, plans, and carries out downloads/uploads
//! with version check, backups and manifest bookkeeping.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use crate::backup::backup_farm;
use crate::cloud::steam::SteamCloud;
use crate::cloud::{CloudBackend, CloudError, CloudFile, sha1_bytes, to_hex};
use crate::manifest::{FarmBase, SyncManifest};
use crate::model::{FarmSnapshot, FileBlob, FileMeta, Resolution, Side};
use crate::paths::{cloud_name_to_rel, group_by_farm, is_farm_rel, rel_to_cloud_name};
use crate::plan::{Action, fingerprint, plan};
use crate::savegame::{read_game_version, read_save_date, read_top_level_text, version_newer};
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
    /// Conflicts only: the in-game date of the phone copy, e.g. "Spring 12, Year 3".
    pub phone_day: Option<String>,
    /// Conflicts only: the in-game date of the Steam Cloud copy.
    pub cloud_day: Option<String>,
    /// Conflicts only: the newest Steam Cloud file timestamp of the farm (unix seconds).
    pub cloud_saved_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum SyncError {
    /// The game is running; close it first.
    GameRunning,
    /// The cloud save was written by a newer game than the target can load.
    SaveTooNew { farm_id: String, save: String, game: String },
    Cloud { e: CloudError },
    /// The phone's saves folder (`LocalStore`) failed.
    Store { e: StoreError },
    /// The app's own storage failed: the sync manifest or the backups.
    Local { msg: String },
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
            SyncError::Local { msg } => write!(f, "app storage error: {msg}"),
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
    SyncError::Local { msg: format!("{what}: {e}") }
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
    /// farm -> fingerprint of the cloud copy.
    cloud_fp: BTreeMap<String, String>,
    /// Cloud farm absent locally -> local farms with the same id up to case.
    /// Android shared storage is case-insensitive, so writing it would land in
    /// those folders.
    case_twins: BTreeMap<String, Vec<String>>,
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
            // Only a conflict asks the user to choose, so only it carries dates.
            let conflict = *action == Action::Conflict;
            let day = |b: Option<&Vec<u8>>| b.filter(|_| conflict).and_then(|b| read_save_date(b));
            let cloud_saved_unix = scan
                .cloud
                .get(farm)
                .filter(|_| conflict)
                .and_then(|v| v.iter().map(|(_, f)| f.timestamp).max())
                .filter(|t| *t > 0);
            out.push(FarmStatus {
                farm_id: farm.clone(),
                farm_name: name(phone_info).or_else(|| name(cloud_info.as_ref())),
                action: *action,
                cloud_version: cloud_info.as_deref().and_then(read_game_version),
                phone_version: phone_info.and_then(|b| read_game_version(b)),
                phone_day: day(phone_info),
                cloud_day: day(cloud_info.as_ref()),
                cloud_saved_unix,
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
        if self.store.is_game_running()? == Some(true) {
            return Err(SyncError::GameRunning);
        }
        let mut scan = self.scan().await?;
        let mut report = SyncReport { uploaded: vec![], downloaded: vec![], skipped_conflicts: vec![] };
        let actions = std::mem::take(&mut scan.actions);
        for (farm, action) in actions {
            let twin = scan.case_twins.contains_key(&farm);
            let action = match (action, resolutions.get(&farm)) {
                (Action::Conflict, Some(Resolution::KeepCloud)) => Action::Download,
                // A case twin has no phone copy under this id: nothing to upload.
                (Action::Conflict, Some(Resolution::KeepPhone)) if !twin => Action::Upload,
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
        let cloud_snaps = group_by_farm(cloud_meta);
        let fps = |snaps: &[FarmSnapshot]| snaps.iter().map(|f| (f.farm_id.clone(), fingerprint(f))).collect();
        let (local_fp, cloud_fp) = (fps(&local_snaps), fps(&cloud_snaps));
        let mut actions = plan(&local_snaps, &cloud_snaps, &manifest);

        let mut case_twins = BTreeMap::new();
        for id in cloud.keys().filter(|id| !local.contains_key(*id)) {
            let lower = id.to_lowercase();
            let twins: Vec<String> = local.keys().filter(|l| l.to_lowercase() == lower).cloned().collect();
            if !twins.is_empty() {
                actions.insert(id.clone(), Action::Conflict);
                case_twins.insert(id.clone(), twins);
            }
        }
        Ok(Scan { local, local_info, cloud, local_fp, cloud_fp, case_twins, actions, manifest })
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

    fn save_base(&self, scan: &mut Scan, farm: &str, base: FarmBase) -> Result<(), SyncError> {
        if scan.manifest.farms.get(farm) == Some(&base) {
            return Ok(());
        }
        scan.manifest.farms.insert(farm.to_string(), base);
        scan.manifest.save(&self.manifest_path).map_err(|e| io_err("save manifest", e))
    }

    /// Both sides identical: make that the base. When the sides differ but
    /// neither changed since the base, the base stays as it is.
    fn record_in_sync(&self, scan: &mut Scan, farm: &str) -> Result<(), SyncError> {
        let (Some(l), Some(c)) = (scan.local_fp.get(farm), scan.cloud_fp.get(farm)) else { return Ok(()) };
        if l != c {
            return Ok(());
        }
        let fp = l.clone();
        self.save_base(scan, farm, FarmBase { phone: fp.clone(), cloud: fp })
    }

    async fn download_farm(&self, scan: &mut Scan, farm: &str) -> Result<(), SyncError> {
        let blobs = self.fetch_cloud_farm(scan, farm).await?;
        if let Some(game) = &self.target_game_version {
            let save = blobs.iter().find(|b| is_info(&b.rel_path)).and_then(|b| read_game_version(&b.bytes));
            if let Some(save) = save.filter(|s| version_newer(s, game)) {
                return Err(SyncError::SaveTooNew { farm_id: farm.to_string(), save, game: game.clone() });
            }
        }
        // Back up every phone folder the write can land in: the farm itself and
        // its case twins.
        let mut targets: Vec<String> = scan.case_twins.get(farm).cloned().unwrap_or_default();
        if scan.local.contains_key(farm) {
            targets.push(farm.to_string());
        }
        for target in &targets {
            let phone = self.read_local_farm(scan, target, 0)?;
            self.backup(Side::Phone, target, &phone)?;
        }
        self.store.write_farm_atomic(farm.to_string(), blobs.clone())?;
        let fp = fingerprint(&snapshot_of(farm, &blobs));
        self.save_base(scan, farm, FarmBase { phone: fp.clone(), cloud: fp })
    }

    async fn upload_farm(&self, scan: &mut Scan, farm: &str) -> Result<(), SyncError> {
        let blobs = self.read_local_farm(scan, farm, now_unix())?;
        if scan.cloud.contains_key(farm) {
            let cloud = self.fetch_cloud_farm(scan, farm).await?;
            self.backup(Side::Cloud, farm, &cloud)?;
        }
        let batch = blobs.iter().map(|b| (rel_to_cloud_name(&b.rel_path), b.clone())).collect();
        self.cloud.upload_batch(batch).await?;
        // The cloud now holds the phone files plus any cloud-only files (uploads
        // never delete), the phone version winning on the same rel path.
        let mut cloud_now: BTreeMap<String, FileMeta> = scan
            .cloud
            .get(farm)
            .into_iter()
            .flatten()
            .map(|(rel, f)| {
                let meta = FileMeta { rel_path: rel.clone(), sha1_hex: f.sha1_hex.to_ascii_lowercase(), size: f.size };
                (rel.clone(), meta)
            })
            .collect();
        let phone = snapshot_of(farm, &blobs);
        for m in &phone.files {
            cloud_now.insert(m.rel_path.clone(), m.clone());
        }
        let cloud = FarmSnapshot { farm_id: farm.to_string(), files: cloud_now.into_values().collect() };
        let base = FarmBase { phone: fingerprint(&phone), cloud: fingerprint(&cloud) };
        self.save_base(scan, farm, base)
    }
}
