use sdv_sync_core::paths::*;

fn full(s: &str) -> String {
    format!("{CLOUD_SAVE_PREFIX}{s}")
}

#[test]
fn round_trip() {
    let c = rel_to_cloud_name("Bob_123/Bob_123");
    assert_eq!(cloud_name_to_rel(&c), Some("Bob_123/Bob_123".to_string()));
}

#[test]
fn no_prefix_is_none() {
    assert_eq!(cloud_name_to_rel("Other/Bob_123/x"), None);
}

#[test]
fn farm_without_file_is_none() {
    assert_eq!(cloud_name_to_rel(&full("Bob_123")), None);
}

#[test]
fn non_ascii_round_trips() {
    let r = "Ферма_9/SaveGameInfo";
    assert_eq!(cloud_name_to_rel(&rel_to_cloud_name(r)), Some(r.to_string()));
}

#[test]
fn spaces_round_trip() {
    let r = "Maksuar_1/Maksuar_1 - Copy";
    assert_eq!(cloud_name_to_rel(&rel_to_cloud_name(r)), Some(r.to_string()));
}

#[test]
fn root_level_file_is_none() {
    assert_eq!(cloud_name_to_rel(&full(".DS_Store")), None);
}

#[test]
fn dot_segments_are_none() {
    for rel in [".", "..", "./x", "../x", "Bob_1/.", "Bob_1/..", "../..", "./."] {
        assert_eq!(cloud_name_to_rel(&full(rel)), None, "{rel}");
    }
}

#[test]
fn dots_inside_names_are_fine() {
    let r = "Bob.1/Bob.1_old..bak";
    assert_eq!(cloud_name_to_rel(&full(r)), Some(r.to_string()));
}

#[test]
fn dot_farm_folders_are_none() {
    // FolderStore skips dot dirs and stages writes in `.sdvsync-tmp-*` / `.sdvsync-old-*`.
    for rel in [".sdvsync-tmp-Bob_1/Bob_1", ".sdvsync-old-Bob_1/SaveGameInfo", ".hidden/x"] {
        assert_eq!(cloud_name_to_rel(&full(rel)), None, "{rel}");
        assert!(!is_farm_rel(rel), "{rel}");
    }
}

#[test]
fn dot_files_inside_farms_are_none() {
    // FolderStore skips dot files when listing and refuses to write them.
    for rel in ["Farm_1/.DS_Store", "Farm_1/.nomedia", "Farm_1/.sdvsync"] {
        assert_eq!(cloud_name_to_rel(&full(rel)), None, "{rel}");
        assert!(!is_farm_rel(rel), "{rel}");
    }
}
