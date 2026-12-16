use sdv_sync_core::backup::backup_farm;
use sdv_sync_core::model::{FileBlob, Side};

fn blob(p: &str, b: &[u8]) -> FileBlob {
    FileBlob { rel_path: p.into(), bytes: b.to_vec(), mtime_unix: 0 }
}

#[test]
fn backup_keeps_newest_five() {
    let dir = std::env::temp_dir().join(format!("sdv_bk_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files = [blob("Bob_123/SaveGameInfo", b"info"), blob("Bob_123/Bob_123", b"data")];
    for t in 1..=6 {
        let p = backup_farm(&dir, Side::Cloud, "Bob_123", &files, t).unwrap();
        assert_eq!(p, dir.join("Bob_123/cloud").join(t.to_string()));
    }
    // other side is independent
    backup_farm(&dir, Side::Phone, "Bob_123", &files, 1).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(dir.join("Bob_123/cloud"))
        .unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["2", "3", "4", "5", "6"]);
    assert_eq!(std::fs::read_dir(dir.join("Bob_123/phone")).unwrap().count(), 1);
    assert_eq!(std::fs::read(dir.join("Bob_123/cloud/6/Bob_123/SaveGameInfo")).unwrap(), b"info");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prunes_numerically_not_lexically() {
    let dir = std::env::temp_dir().join(format!("sdv_bk2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let files = [blob("F/x", b"1")];
    for t in [9, 10, 11, 12, 13, 100] {
        backup_farm(&dir, Side::Phone, "F", &files, t).unwrap();
    }
    assert!(!dir.join("F/phone/9").exists());
    assert!(dir.join("F/phone/100").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
