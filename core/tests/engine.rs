use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use sdv_sync_core::cloud::CloudBackend;
use sdv_sync_core::cloud::fake::FakeCloud;
use sdv_sync_core::engine::{SyncEngine, SyncError};
use sdv_sync_core::manifest::SyncManifest;
use sdv_sync_core::model::{FileBlob, Resolution};
use sdv_sync_core::paths::rel_to_cloud_name;
use sdv_sync_core::plan::Action;
use sdv_sync_core::store::{LocalStore, StoreError};

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// In-memory phone store. `files` is shared so tests can inspect it after the
/// store is boxed into the engine.
struct MemStore {
    files: Files,
    running: Result<Option<bool>, StoreError>,
}

impl LocalStore for MemStore {
    fn list_files(&self) -> Result<Vec<String>, StoreError> {
        Ok(self.files.lock().unwrap().keys().cloned().collect())
    }
    fn read(&self, rel_path: String) -> Result<Vec<u8>, StoreError> {
        self.files.lock().unwrap().get(&rel_path).cloned().ok_or(StoreError::NotFound)
    }
    fn write_farm_atomic(&self, farm_id: String, files: Vec<FileBlob>) -> Result<(), StoreError> {
        let mut m = self.files.lock().unwrap();
        // Like FolderStore: dot files are never written.
        if files.iter().any(|f| f.rel_path.split('/').nth(1).is_none_or(|n| n.starts_with('.'))) {
            return Err(StoreError::Io { msg: "bad file".into() });
        }
        let prefix = format!("{farm_id}/");
        m.retain(|k, _| !k.starts_with(&prefix));
        for f in files {
            m.insert(f.rel_path, f.bytes);
        }
        Ok(())
    }
    fn is_game_running(&self) -> Result<Option<bool>, StoreError> {
        self.running.clone()
    }
}

struct Env {
    dir: PathBuf,
    phone: Files,
}

impl Env {
    fn new(name: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("sdv_engine_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Env { dir, phone: Arc::default() }
    }
    fn manifest_path(&self) -> PathBuf {
        self.dir.join("manifest.json")
    }
    fn backups(&self) -> PathBuf {
        self.dir.join("backups")
    }
    fn engine_with(&self, cloud: Arc<FakeCloud>, running: Option<bool>, game: Option<&str>) -> Arc<SyncEngine> {
        self.engine_full(cloud, Ok(running), game)
    }
    fn engine_full(
        &self,
        cloud: Arc<FakeCloud>,
        running: Result<Option<bool>, StoreError>,
        game: Option<&str>,
    ) -> Arc<SyncEngine> {
        let cloud: Arc<dyn CloudBackend> = cloud;
        SyncEngine::with_backend(
            cloud,
            Box::new(MemStore { files: self.phone.clone(), running }),
            self.manifest_path().to_string_lossy().into_owned(),
            self.backups().to_string_lossy().into_owned(),
            game.map(str::to_string),
        )
    }
    fn engine(&self, cloud: Arc<FakeCloud>) -> Arc<SyncEngine> {
        self.engine_with(cloud, None, None)
    }
    fn put_phone(&self, rel: &str, bytes: &[u8]) {
        self.phone.lock().unwrap().insert(rel.into(), bytes.to_vec());
    }
    fn phone(&self) -> BTreeMap<String, Vec<u8>> {
        self.phone.lock().unwrap().clone()
    }
    fn manifest(&self) -> SyncManifest {
        SyncManifest::load(&self.manifest_path()).unwrap()
    }
}

fn info(name: &str, version: &str) -> Vec<u8> {
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><Farmer><name>{name}</name><gameVersion>{version}</gameVersion></Farmer>"
    )
    .into_bytes()
}

fn dated_info(name: &str, day: u32, season: u32, year: u32) -> Vec<u8> {
    format!(
        "<Farmer><name>{name}</name><dayOfMonthForSaveGame>{day}</dayOfMonthForSaveGame><seasonForSaveGame>{season}</seasonForSaveGame><yearForSaveGame>{year}</yearForSaveGame><gameVersion>1.6.15</gameVersion></Farmer>"
    )
    .into_bytes()
}

fn put_cloud(c: &FakeCloud, rel: &str, bytes: &[u8]) {
    c.insert(&rel_to_cloud_name(rel), bytes.to_vec());
}

fn no_res() -> HashMap<String, Resolution> {
    HashMap::new()
}

/// Phone has Bob_123 (synced once to a clean cloud), then the cloud copy is
/// replaced by `cloud`'s content: returns the env with a manifest that makes
/// the next plan a Download.
async fn synced_then_cloud_changed(name: &str, cloud: &FakeCloud) -> Env {
    let env = Env::new(name);
    env.put_phone("Bob_123/SaveGameInfo", &info("Bob", "1.5.6"));
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let first = Arc::new(FakeCloud::new());
    let r = env.engine(first).sync(no_res()).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    put_cloud(cloud, "Bob_123/SaveGameInfo", &info("Bob", "1.6.15"));
    put_cloud(cloud, "Bob_123/Bob_123", b"cloud-data");
    env
}

#[tokio::test]
async fn first_sync_downloads_cloud_only_farm() {
    let env = Env::new("dl");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Bob_123/SaveGameInfo", &info("Bob", "1.6.15"));
    put_cloud(&cloud, "Bob_123/Bob_123", b"cloud-data");
    cloud.insert(&format!("{}{}", sdv_sync_core::paths::CLOUD_SAVE_PREFIX, ".DS_Store"), b"junk".to_vec());

    let r = env.engine(cloud).sync(no_res()).await.unwrap();
    assert_eq!(r.downloaded, vec!["Bob_123".to_string()]);
    assert!(r.uploaded.is_empty() && r.skipped_conflicts.is_empty());
    let phone = env.phone();
    assert_eq!(phone.len(), 2, "{:?}", phone.keys());
    assert_eq!(phone["Bob_123/Bob_123"], b"cloud-data");
    assert!(env.manifest().farms.contains_key("Bob_123"));
}

#[tokio::test]
async fn cloud_dot_file_in_farm_is_ignored() {
    let env = Env::new("dotfile");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Farm_1/SaveGameInfo", &info("Ann", "1.6.15"));
    put_cloud(&cloud, "Farm_1/Farm_1", b"cloud-data");
    put_cloud(&cloud, "Farm_1/.DS_Store", b"junk");

    let st = env.engine(cloud.clone()).preview().await.unwrap();
    assert_eq!(st.len(), 1);
    assert_eq!(st[0].action, Action::Download);
    let r = env.engine(cloud.clone()).sync(no_res()).await.unwrap();
    assert_eq!(r.downloaded, vec!["Farm_1".to_string()]);
    let phone = env.phone();
    assert_eq!(phone.keys().cloned().collect::<Vec<_>>(), vec!["Farm_1/Farm_1", "Farm_1/SaveGameInfo"]);

    let st = env.engine(cloud).preview().await.unwrap();
    assert_eq!(st[0].action, Action::InSync);
}

#[tokio::test]
async fn first_sync_uploads_phone_only_farm() {
    let env = Env::new("ul");
    env.put_phone("Bob_123/SaveGameInfo", &info("Bob", "1.6.15"));
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());

    let r = env.engine(cloud.clone()).sync(no_res()).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    assert!(r.downloaded.is_empty());
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), Some(b"phone-data".to_vec()));
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/SaveGameInfo")), Some(info("Bob", "1.6.15")));
    assert!(env.manifest().farms.contains_key("Bob_123"));
}

#[tokio::test]
async fn second_sync_is_in_sync() {
    let env = Env::new("again");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Ann_9/Ann_9", b"ann");
    let engine = env.engine(cloud);
    let r = engine.sync(no_res()).await.unwrap();
    assert_eq!((r.uploaded.len(), r.downloaded.len()), (1, 1));

    let r = engine.sync(no_res()).await.unwrap();
    assert!(r.uploaded.is_empty() && r.downloaded.is_empty() && r.skipped_conflicts.is_empty());
    let statuses = engine.preview().await.unwrap();
    assert_eq!(statuses.len(), 2);
    assert!(statuses.iter().all(|s| s.action == Action::InSync), "{statuses:?}");
}

#[tokio::test]
async fn sync_refuses_when_game_running() {
    let env = Env::new("running");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Ann_9/Ann_9", b"ann");
    let before = env.phone();

    let err = env.engine_with(cloud.clone(), Some(true), None).sync(no_res()).await.unwrap_err();
    assert!(matches!(err, SyncError::GameRunning), "{err:?}");
    assert_eq!(env.phone(), before);
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), None);
    assert!(!env.manifest_path().exists());

    // Some(false) and None both proceed.
    env.engine_with(cloud, Some(false), None).sync(no_res()).await.unwrap();
}

#[tokio::test]
async fn failed_download_leaves_local_untouched() {
    let cloud = Arc::new(FakeCloud {
        fail_download_of: Some(rel_to_cloud_name("Bob_123/SaveGameInfo")), // 2nd file in name order
        ..Default::default()
    });
    let env = synced_then_cloud_changed("faildl", &cloud).await;
    let phone_before = env.phone();
    let manifest_before = std::fs::read(env.manifest_path()).unwrap();

    let err = env.engine(cloud).sync(no_res()).await.unwrap_err();
    assert!(matches!(err, SyncError::Cloud { .. }), "{err:?}");
    assert_eq!(env.phone(), phone_before);
    assert_eq!(std::fs::read(env.manifest_path()).unwrap(), manifest_before);
}

#[tokio::test]
async fn download_blocked_when_save_newer_than_game() {
    let cloud = Arc::new(FakeCloud::new());
    let env = synced_then_cloud_changed("toonew", &cloud).await;
    let phone_before = env.phone();

    let err = env.engine_with(cloud.clone(), None, Some("1.5.6.52")).sync(no_res()).await.unwrap_err();
    match err {
        SyncError::SaveTooNew { farm_id, save, game } => {
            assert_eq!((farm_id.as_str(), save.as_str(), game.as_str()), ("Bob_123", "1.6.15", "1.5.6.52"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(env.phone(), phone_before);

    // Without a target version (Cinderbox) the same download goes through.
    let r = env.engine(cloud).sync(no_res()).await.unwrap();
    assert_eq!(r.downloaded, vec!["Bob_123".to_string()]);
    assert_eq!(env.phone()["Bob_123/Bob_123"], b"cloud-data");
    // ...and the phone copy was backed up first.
    let bk = env.backups().join("Bob_123/phone");
    let stamp = std::fs::read_dir(&bk).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(stamp.join("Bob_123/Bob_123")).unwrap(), b"phone-data");
}

/// Both sides differ and there is no manifest entry: a conflict.
fn conflicting(name: &str) -> (Env, Arc<FakeCloud>) {
    let env = Env::new(name);
    env.put_phone("Bob_123/SaveGameInfo", &info("Bob", "1.6.15"));
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Bob_123/SaveGameInfo", &info("Bob", "1.6.14"));
    put_cloud(&cloud, "Bob_123/Bob_123", b"cloud-data");
    (env, cloud)
}

#[tokio::test]
async fn conflict_without_resolution_is_skipped() {
    let (env, cloud) = conflicting("conflict");
    let before = env.phone();
    let engine = env.engine(cloud.clone());

    let statuses = engine.preview().await.unwrap();
    assert_eq!(statuses.len(), 1);
    let s = &statuses[0];
    assert_eq!(s.action, Action::Conflict);
    assert_eq!(s.farm_name.as_deref(), Some("Bob"));
    assert_eq!(s.phone_version.as_deref(), Some("1.6.15"));
    assert_eq!(s.cloud_version.as_deref(), Some("1.6.14"));

    let r = engine.sync(no_res()).await.unwrap();
    assert_eq!(r.skipped_conflicts, vec!["Bob_123".to_string()]);
    assert!(r.uploaded.is_empty() && r.downloaded.is_empty());
    assert_eq!(env.phone(), before);
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), Some(b"cloud-data".to_vec()));
    assert!(!env.manifest().farms.contains_key("Bob_123"));
}

#[tokio::test]
async fn conflict_keep_phone_uploads_and_backs_up_cloud() {
    let (env, cloud) = conflicting("keepphone");
    let res = HashMap::from([("Bob_123".to_string(), Resolution::KeepPhone)]);

    let r = env.engine(cloud.clone()).sync(res).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), Some(b"phone-data".to_vec()));
    let bk = env.backups().join("Bob_123/cloud");
    let stamp = std::fs::read_dir(&bk).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(stamp.join("Bob_123/Bob_123")).unwrap(), b"cloud-data");
    assert!(env.manifest().farms.contains_key("Bob_123"));

    let again = env.engine(cloud).sync(no_res()).await.unwrap();
    assert!(again.uploaded.is_empty() && again.downloaded.is_empty() && again.skipped_conflicts.is_empty());
}

#[tokio::test]
async fn conflict_keep_cloud_downloads() {
    let (env, cloud) = conflicting("keepcloud");
    let res = HashMap::from([("Bob_123".to_string(), Resolution::KeepCloud)]);
    let r = env.engine(cloud).sync(res).await.unwrap();
    assert_eq!(r.downloaded, vec!["Bob_123".to_string()]);
    assert_eq!(env.phone()["Bob_123/Bob_123"], b"cloud-data");
    assert!(env.backups().join("Bob_123/phone").exists());
}

#[tokio::test]
async fn preview_prefers_phone_name_and_falls_back_to_cloud() {
    let env = Env::new("names");
    env.put_phone("Bob_123/SaveGameInfo", &info("Phone Bob", "1.6.15"));
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Bob_123/SaveGameInfo", &info("Cloud Bob", "1.6.15"));
    put_cloud(&cloud, "Ann_9/SaveGameInfo", &info("Ann", "1.6.8"));
    put_cloud(&cloud, "NoInfo_1/NoInfo_1", b"x");
    let st = env.engine(cloud).preview().await.unwrap();
    let by: HashMap<_, _> = st.iter().map(|s| (s.farm_id.as_str(), s)).collect();
    assert_eq!(by["Bob_123"].farm_name.as_deref(), Some("Phone Bob"));
    assert_eq!(by["Bob_123"].action, Action::Conflict);
    assert_eq!(by["Ann_9"].farm_name.as_deref(), Some("Ann"));
    assert_eq!(by["Ann_9"].cloud_version.as_deref(), Some("1.6.8"));
    assert_eq!(by["Ann_9"].phone_version, None);
    assert_eq!(by["Ann_9"].action, Action::Download);
    assert_eq!(by["NoInfo_1"].farm_name, None);
}

#[tokio::test]
async fn preview_shows_dates_only_for_conflicts() {
    let env = Env::new("dates");
    env.put_phone("Bob_123/SaveGameInfo", &dated_info("Bob", 12, 0, 3));
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    env.put_phone("Up_7/SaveGameInfo", &dated_info("Up", 2, 1, 1));
    let cloud = Arc::new(FakeCloud { timestamp: 1_700_000_000, ..Default::default() });
    put_cloud(&cloud, "Bob_123/SaveGameInfo", &dated_info("Bob", 5, 2, 4));
    put_cloud(&cloud, "Bob_123/Bob_123", b"cloud-data");
    put_cloud(&cloud, "Ann_9/SaveGameInfo", &dated_info("Ann", 1, 3, 2));

    let st = env.engine(cloud).preview().await.unwrap();
    let by: HashMap<_, _> = st.iter().map(|s| (s.farm_id.as_str(), s)).collect();
    let bob = by["Bob_123"];
    assert_eq!(bob.action, Action::Conflict);
    assert_eq!(bob.phone_day.as_deref(), Some("Spring 12, Year 3"));
    assert_eq!(bob.cloud_day.as_deref(), Some("Fall 5, Year 4"));
    assert_eq!(bob.cloud_saved_unix, Some(1_700_000_000));
    for id in ["Ann_9", "Up_7"] {
        let s = by[id];
        assert_ne!(s.action, Action::Conflict, "{id}");
        assert_eq!((s.phone_day.as_deref(), s.cloud_day.as_deref(), s.cloud_saved_unix), (None, None, None), "{id}");
    }
}

#[tokio::test]
async fn conflict_dates_missing_when_not_in_save_game_info() {
    let (env, cloud) = conflicting("nodates");
    let st = env.engine(cloud).preview().await.unwrap();
    assert_eq!(st[0].action, Action::Conflict);
    assert_eq!((st[0].phone_day.as_deref(), st[0].cloud_day.as_deref()), (None, None));
    assert_eq!(st[0].cloud_saved_unix, None, "FakeCloud timestamp 0 means unknown");
}

#[tokio::test]
async fn malformed_local_paths_are_ignored() {
    let env = Env::new("badpaths");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    for bad in [
        "loose_file",
        "../evil/x",
        "Bob_123/../x",
        "./Bob_123",
        "Bob_123//x",
        "A/b/c",
        "/abs",
        "Bob_123/",
        ".sdvsync-tmp-Bob_123/Bob_123",
        ".sdvsync-old-Bob_123/Bob_123",
        "Bob_123/.nomedia",
    ] {
        env.put_phone(bad, b"bad");
    }
    let cloud = Arc::new(FakeCloud::new());
    let r = env.engine(cloud.clone()).sync(no_res()).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    let names: Vec<String> = cloud.files.lock().unwrap().keys().cloned().collect();
    assert_eq!(names, vec![rel_to_cloud_name("Bob_123/Bob_123")]);
}

#[tokio::test]
async fn upload_failure_keeps_completed_farms_recorded() {
    let env = Env::new("partial");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud { fail_upload: true, ..Default::default() });
    put_cloud(&cloud, "Ann_9/Ann_9", b"ann"); // "Ann_9" downloads before "Bob_123" uploads
    let err = env.engine(cloud).sync(no_res()).await.unwrap_err();
    assert!(matches!(err, SyncError::Cloud { .. }), "{err:?}");
    let m = env.manifest();
    assert!(m.farms.contains_key("Ann_9"));
    assert!(!m.farms.contains_key("Bob_123"));
}

#[tokio::test]
async fn identical_farm_is_recorded_then_one_sided_change_uploads() {
    let env = Env::new("identical");
    env.put_phone("Bob_123/Bob_123", b"same");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Bob_123/Bob_123", b"same");

    let engine = env.engine(cloud.clone());
    assert!(engine.preview().await.unwrap().iter().all(|s| s.action == Action::InSync));
    assert!(!env.manifest_path().exists(), "preview must not write the manifest");
    let r = engine.sync(no_res()).await.unwrap();
    assert!(r.uploaded.is_empty() && r.downloaded.is_empty() && r.skipped_conflicts.is_empty());
    assert!(env.manifest().farms.contains_key("Bob_123"));

    env.put_phone("Bob_123/Bob_123", b"played on phone");
    let r = engine.sync(no_res()).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), Some(b"played on phone".to_vec()));
}

#[tokio::test]
async fn upload_committed_but_err_is_recorded_as_in_sync_next_time() {
    let env = Env::new("committederr");
    env.put_phone("Bob_123/Bob_123", b"v1");
    let ok_cloud = Arc::new(FakeCloud::new());
    env.engine(ok_cloud.clone()).sync(no_res()).await.unwrap();

    // Phone changes; the upload commits every file but reports an error.
    env.put_phone("Bob_123/Bob_123", b"v2");
    let cloud = Arc::new(FakeCloud { fail_after_commit: true, ..Default::default() });
    put_cloud(&cloud, "Bob_123/Bob_123", b"v1");
    let err = env.engine(cloud.clone()).sync(no_res()).await.unwrap_err();
    assert!(matches!(err, SyncError::Cloud { .. }), "{err:?}");
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), Some(b"v2".to_vec()));
    let stale = env.manifest().farms["Bob_123"].clone();

    // Next sync: both sides equal -> InSync, and the new base is recorded.
    let engine = env.engine(ok_cloud.clone());
    ok_cloud.insert(&rel_to_cloud_name("Bob_123/Bob_123"), b"v2".to_vec());
    let r = engine.sync(no_res()).await.unwrap();
    assert!(r.uploaded.is_empty() && r.downloaded.is_empty() && r.skipped_conflicts.is_empty());
    assert_ne!(env.manifest().farms["Bob_123"], stale);

    // A cloud-only change now plans a Download, not a Conflict.
    ok_cloud.insert(&rel_to_cloud_name("Bob_123/Bob_123"), b"v3 from pc".to_vec());
    let r = engine.sync(no_res()).await.unwrap();
    assert_eq!(r.downloaded, vec!["Bob_123".to_string()]);
    assert_eq!(env.phone()["Bob_123/Bob_123"], b"v3 from pc");
}

/// Real cloud farms carry files the phone never has (e.g. `_SVEMERG`, `- Copy`).
/// Uploads don't delete them, so the base must remember each side separately.
#[tokio::test]
async fn cloud_only_extra_file_conflicts_once_then_tracks_changes() {
    let env = Env::new("extrafile");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Bob_123/Bob_123", b"phone-data");
    put_cloud(&cloud, "Bob_123/Bob_123_SVEMERG", b"emergency");
    let engine = env.engine(cloud.clone());

    let r = engine.sync(no_res()).await.unwrap();
    assert_eq!(r.skipped_conflicts, vec!["Bob_123".to_string()]);
    let res = HashMap::from([("Bob_123".to_string(), Resolution::KeepPhone)]);
    let r = engine.sync(res).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123_SVEMERG")), Some(b"emergency".to_vec()));
    let base = env.manifest().farms["Bob_123"].clone();
    assert_ne!(base.phone, base.cloud, "cloud keeps its extra file");

    // Nothing changed on either side: InSync, not a Conflict.
    let st = engine.preview().await.unwrap();
    assert_eq!(st[0].action, Action::InSync, "{st:?}");
    let r = engine.sync(no_res()).await.unwrap();
    assert!(r.uploaded.is_empty() && r.downloaded.is_empty() && r.skipped_conflicts.is_empty(), "{r:?}");

    // A phone-only change uploads.
    env.put_phone("Bob_123/Bob_123", b"played on phone");
    assert_eq!(engine.preview().await.unwrap()[0].action, Action::Upload);
    let r = engine.sync(no_res()).await.unwrap();
    assert_eq!(r.uploaded, vec!["Bob_123".to_string()]);
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), Some(b"played on phone".to_vec()));
    assert_eq!(engine.preview().await.unwrap()[0].action, Action::InSync);

    // A cloud-only change downloads.
    put_cloud(&cloud, "Bob_123/Bob_123", b"played on pc");
    assert_eq!(engine.preview().await.unwrap()[0].action, Action::Download);
}

/// Android shared storage is case-insensitive: writing cloud `Bob_1` would land
/// in the phone's `bob_1` folder, which the scan filed under another id.
#[tokio::test]
async fn cloud_farm_matching_phone_farm_by_case_is_conflict() {
    let env = Env::new("casetwin");
    env.put_phone("bob_1/bob_1", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());
    put_cloud(&cloud, "Bob_1/Bob_1", b"cloud-data");
    let engine = env.engine(cloud.clone());

    let st = engine.preview().await.unwrap();
    let by: HashMap<_, _> = st.iter().map(|s| (s.farm_id.as_str(), s.action)).collect();
    assert_eq!(by["Bob_1"], Action::Conflict, "{st:?}");

    let before = env.phone();
    let r = engine.sync(no_res()).await.unwrap();
    assert!(r.skipped_conflicts.contains(&"Bob_1".to_string()), "{r:?}");
    assert!(r.downloaded.is_empty(), "{r:?}");
    assert_eq!(env.phone()["bob_1/bob_1"], before["bob_1/bob_1"]);
    assert!(!env.phone().contains_key("Bob_1/Bob_1"));

    // Keep Steam Cloud backs up the phone farm it would land on first.
    let res = HashMap::from([("Bob_1".to_string(), Resolution::KeepCloud)]);
    let r = engine.sync(res).await.unwrap();
    assert_eq!(r.downloaded, vec!["Bob_1".to_string()]);
    let bk = env.backups().join("bob_1/phone");
    let stamp = std::fs::read_dir(&bk).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(stamp.join("bob_1/bob_1")).unwrap(), b"phone-data");
}

#[tokio::test]
async fn unreadable_manifest_is_local_error() {
    let env = Env::new("badmanifest");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    std::fs::write(env.manifest_path(), b"{not json").unwrap();
    let err = env.engine(Arc::new(FakeCloud::new())).sync(no_res()).await.unwrap_err();
    assert!(matches!(err, SyncError::Local { .. }), "{err:?}");
}

#[tokio::test]
async fn backup_failure_is_local_error() {
    let (env, cloud) = conflicting("badbackup");
    std::fs::write(env.backups(), b"a file where the backup dir should be").unwrap();
    let res = HashMap::from([("Bob_123".to_string(), Resolution::KeepCloud)]);
    let err = env.engine(cloud).sync(res).await.unwrap_err();
    assert!(matches!(err, SyncError::Local { .. }), "{err:?}");
}

#[tokio::test]
async fn game_running_check_failure_is_store_error() {
    let env = Env::new("runningerr");
    env.put_phone("Bob_123/Bob_123", b"phone-data");
    let cloud = Arc::new(FakeCloud::new());
    let engine = env.engine_full(cloud.clone(), Err(StoreError::Io { msg: "kotlin threw".into() }), None);
    let err = engine.sync(no_res()).await.unwrap_err();
    assert!(matches!(err, SyncError::Store { e: StoreError::Io { .. } }), "{err:?}");
    assert_eq!(cloud.get(&rel_to_cloud_name("Bob_123/Bob_123")), None);
}
