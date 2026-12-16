use sdv_sync_core::manifest::SyncManifest;
use sdv_sync_core::model::{FarmSnapshot, FileMeta};
use sdv_sync_core::plan::*;

fn farm(id: &str, content: &str) -> FarmSnapshot {
    FarmSnapshot {
        farm_id: id.into(),
        files: vec![FileMeta { rel_path: format!("{id}/{id}"), sha1_hex: content.into(), size: 1 }],
    }
}
fn manifest(id: &str, f: &FarmSnapshot) -> SyncManifest {
    let mut m = SyncManifest::default();
    m.farms.insert(id.into(), fingerprint(f));
    m
}
fn one(l: Option<&FarmSnapshot>, c: Option<&FarmSnapshot>, m: &SyncManifest) -> Action {
    let l: Vec<_> = l.cloned().into_iter().collect();
    let c: Vec<_> = c.cloned().into_iter().collect();
    plan(&l, &c, m)["A"]
}

#[test]
fn plan_in_sync() {
    let a = farm("A", "x");
    assert_eq!(one(Some(&a), Some(&a), &SyncManifest::default()), Action::InSync);
}
#[test]
fn plan_download_when_local_missing() {
    assert_eq!(one(None, Some(&farm("A", "x")), &SyncManifest::default()), Action::Download);
}
#[test]
fn plan_upload_when_cloud_missing() {
    assert_eq!(one(Some(&farm("A", "x")), None, &SyncManifest::default()), Action::Upload);
}
#[test]
fn plan_conflict_on_first_sync_when_different() {
    assert_eq!(one(Some(&farm("A", "x")), Some(&farm("A", "y")), &SyncManifest::default()), Action::Conflict);
}
#[test]
fn plan_download_when_only_cloud_changed() {
    let p = farm("A", "x");
    assert_eq!(one(Some(&p), Some(&farm("A", "y")), &manifest("A", &p)), Action::Download);
}
#[test]
fn plan_upload_when_only_phone_changed() {
    let p = farm("A", "x");
    assert_eq!(one(Some(&farm("A", "y")), Some(&p), &manifest("A", &p)), Action::Upload);
}
#[test]
fn plan_conflict_when_both_changed() {
    let p = farm("A", "x");
    assert_eq!(one(Some(&farm("A", "y")), Some(&farm("A", "z")), &manifest("A", &p)), Action::Conflict);
}
#[test]
fn fingerprint_is_order_independent() {
    let f1 = FileMeta { rel_path: "A/a".into(), sha1_hex: "1".into(), size: 1 };
    let f2 = FileMeta { rel_path: "A/b".into(), sha1_hex: "2".into(), size: 1 };
    let a = FarmSnapshot { farm_id: "A".into(), files: vec![f1.clone(), f2.clone()] };
    let b = FarmSnapshot { farm_id: "A".into(), files: vec![f2, f1] };
    assert_eq!(fingerprint(&a), fingerprint(&b));
}
#[test]
fn manifest_missing_file_is_empty() {
    let m = SyncManifest::load(std::path::Path::new("/nonexistent/dir/m.json")).unwrap();
    assert!(m.farms.is_empty());
}
#[test]
fn manifest_save_load_round_trip() {
    let d = std::env::temp_dir().join(format!("sdvm{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("m.json");
    let mut m = SyncManifest::default();
    m.farms.insert("A".into(), "fp".into());
    m.save(&p).unwrap();
    assert_eq!(SyncManifest::load(&p).unwrap(), m);
    std::fs::remove_dir_all(&d).unwrap();
}
