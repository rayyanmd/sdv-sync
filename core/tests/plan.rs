use sdv_sync_core::manifest::{FarmBase, SyncManifest};
use sdv_sync_core::model::{FarmSnapshot, FileMeta};
use sdv_sync_core::plan::*;

fn farm(id: &str, content: &str) -> FarmSnapshot {
    FarmSnapshot {
        farm_id: id.into(),
        files: vec![FileMeta { rel_path: format!("{id}/{id}"), sha1_hex: content.into(), size: 1 }],
    }
}
/// Manifest whose base for `id` is `phone` on the phone and `cloud` in the cloud.
fn manifest(id: &str, phone: &FarmSnapshot, cloud: &FarmSnapshot) -> SyncManifest {
    let mut m = SyncManifest::default();
    m.farms.insert(id.into(), FarmBase { phone: fingerprint(phone), cloud: fingerprint(cloud) });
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
    // L == C wins even when both moved away from the base.
    let p = farm("A", "old");
    assert_eq!(one(Some(&a), Some(&a), &manifest("A", &p, &p)), Action::InSync);
}
#[test]
fn plan_download_when_local_missing() {
    assert_eq!(one(None, Some(&farm("A", "x")), &SyncManifest::default()), Action::Download);
    let p = farm("A", "x");
    assert_eq!(one(None, Some(&farm("A", "y")), &manifest("A", &p, &p)), Action::Download);
}
#[test]
fn plan_upload_when_cloud_missing() {
    assert_eq!(one(Some(&farm("A", "x")), None, &SyncManifest::default()), Action::Upload);
    let p = farm("A", "x");
    assert_eq!(one(Some(&farm("A", "y")), None, &manifest("A", &p, &p)), Action::Upload);
}
#[test]
fn plan_conflict_on_first_sync_when_different() {
    assert_eq!(one(Some(&farm("A", "x")), Some(&farm("A", "y")), &SyncManifest::default()), Action::Conflict);
}
#[test]
fn plan_download_when_only_cloud_changed() {
    let p = farm("A", "x");
    assert_eq!(one(Some(&p), Some(&farm("A", "y")), &manifest("A", &p, &p)), Action::Download);
    // Sides differed at the base (cloud-only extra file); only the cloud moved.
    let pc = farm("A", "x+extra");
    assert_eq!(one(Some(&p), Some(&farm("A", "y")), &manifest("A", &p, &pc)), Action::Download);
}
#[test]
fn plan_upload_when_only_phone_changed() {
    let p = farm("A", "x");
    assert_eq!(one(Some(&farm("A", "y")), Some(&p), &manifest("A", &p, &p)), Action::Upload);
    let pc = farm("A", "x+extra");
    assert_eq!(one(Some(&farm("A", "y")), Some(&pc), &manifest("A", &p, &pc)), Action::Upload);
}
#[test]
fn plan_conflict_when_both_changed() {
    let p = farm("A", "x");
    assert_eq!(one(Some(&farm("A", "y")), Some(&farm("A", "z")), &manifest("A", &p, &p)), Action::Conflict);
}
#[test]
fn plan_in_sync_when_neither_side_changed_but_sides_differ() {
    let (l, c) = (farm("A", "phone"), farm("A", "phone+cloud-only-file"));
    assert_eq!(one(Some(&l), Some(&c), &manifest("A", &l, &c)), Action::InSync);
}
#[test]
fn fingerprint_is_order_independent() {
    let f1 = FileMeta { rel_path: "A/a".into(), sha1_hex: "1".into(), size: 1 };
    let f2 = FileMeta { rel_path: "A/b".into(), sha1_hex: "2".into(), size: 1 };
    let a = FarmSnapshot { farm_id: "A".into(), files: vec![f1.clone(), f2.clone()] };
    let b = FarmSnapshot { farm_id: "A".into(), files: vec![f2, f1] };
    assert_eq!(fingerprint(&a), fingerprint(&b));
}
/// Pins the persisted format: changing it would turn every farm into a Conflict.
#[test]
fn fingerprint_known_value() {
    let f = FarmSnapshot {
        farm_id: "Bob_1".into(),
        files: vec![
            FileMeta {
                rel_path: "Bob_1/SaveGameInfo".into(),
                sha1_hex: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
                size: 3,
            },
            FileMeta {
                rel_path: "Bob_1/Bob_1".into(),
                sha1_hex: "da39a3ee5e6b4b0d3255bfef95601890afd80709".into(),
                size: 0,
            },
        ],
    };
    assert_eq!(fingerprint(&f), "faf1749dade45c5f48ec34008d0ddf85b1b2dcd8");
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
    m.farms.insert("A".into(), FarmBase { phone: "pfp".into(), cloud: "cfp".into() });
    m.save(&p).unwrap();
    assert_eq!(SyncManifest::load(&p).unwrap(), m);
    std::fs::remove_dir_all(&d).unwrap();
}
#[test]
fn manifest_in_old_format_is_an_error() {
    let d = std::env::temp_dir().join(format!("sdvm_old{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("m.json");
    std::fs::write(&p, br#"{"farms":{"A":"fp"}}"#).unwrap();
    assert!(SyncManifest::load(&p).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}
