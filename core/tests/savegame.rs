use sdv_sync_core::savegame::{read_game_version, version_newer};

#[test]
fn reads_version_from_save_game_info() {
    let xml = b"<Farmer><gameVersion>1.6.15</gameVersion></Farmer>";
    assert_eq!(read_game_version(xml), Some("1.6.15".to_string()));
}

#[test]
fn reads_version_with_bom_and_declaration() {
    let xml = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><Farmer xmlns:xsi=\"x\"><name>Bob</name><gameVersion>1.6.15</gameVersion></Farmer>";
    assert_eq!(read_game_version(xml.as_bytes()), Some("1.6.15".to_string()));
}

#[test]
fn ignores_nested_game_version() {
    let xml = b"<Farmer><child><gameVersion>9.9</gameVersion></child></Farmer>";
    assert_eq!(read_game_version(xml), None);
}

#[test]
fn missing_version_is_none() {
    assert_eq!(read_game_version(b"<Farmer><name>Bob</name></Farmer>"), None);
    assert_eq!(read_game_version(b"not xml at all"), None);
}

#[test]
fn version_compare() {
    assert!(!version_newer("1.6.15", "1.6.15.0"));
    assert!(!version_newer("1.6.9", "1.6.15"));
    assert!(version_newer("1.6.15", "1.5.6.52"));
}

#[test]
fn reads_top_level_name_not_nested_ones() {
    use sdv_sync_core::savegame::read_top_level_text;
    let xml = "\u{feff}<?xml version=\"1.0\"?><Farmer><items><Item><name>Axe</name></Item></items><name>Bob &amp; Co &#x41;</name><gameVersion>1.6.15</gameVersion></Farmer>";
    assert_eq!(read_top_level_text(xml.as_bytes(), "name"), Some("Bob & Co A".to_string()));
    assert_eq!(read_top_level_text(xml.as_bytes(), "gameVersion"), Some("1.6.15".to_string()));
    assert_eq!(read_top_level_text(xml.as_bytes(), "missing"), None);
}

/// Trimmed from a real 1.6.15 SaveGameInfo (Cinderbox): the farmer's name, one
/// inventory item, the in-game date and version, in the original layout.
const REAL_INFO: &[u8] = include_bytes!("fixtures/SaveGameInfo");

#[test]
fn reads_in_game_date_from_real_save_game_info() {
    use sdv_sync_core::savegame::{read_save_date, read_top_level_text};
    assert_eq!(read_save_date(REAL_INFO), Some("Spring 6, Year 1".to_string()));
    assert_eq!(read_game_version(REAL_INFO), Some("1.6.15".to_string()));
    assert_eq!(read_top_level_text(REAL_INFO, "name"), Some("kevin".to_string()));
}

#[test]
fn save_date_seasons_and_missing_parts() {
    use sdv_sync_core::savegame::read_save_date;
    let xml = |d: &str, s: &str, y: &str| {
        format!("<Farmer><dayOfMonthForSaveGame>{d}</dayOfMonthForSaveGame><seasonForSaveGame>{s}</seasonForSaveGame><yearForSaveGame>{y}</yearForSaveGame></Farmer>")
    };
    assert_eq!(read_save_date(xml("28", "3", "12").as_bytes()), Some("Winter 28, Year 12".to_string()));
    assert_eq!(read_save_date(xml("1", "1", "2").as_bytes()), Some("Summer 1, Year 2".to_string()));
    assert_eq!(read_save_date(xml("9", "fall", "3").as_bytes()), Some("Fall 9, Year 3".to_string()));
    assert_eq!(read_save_date(xml("9", "7", "3").as_bytes()), None);
    assert_eq!(read_save_date(xml("x", "0", "3").as_bytes()), None);
    assert_eq!(read_save_date(b"<Farmer><yearForSaveGame>3</yearForSaveGame></Farmer>"), None);
    assert_eq!(read_save_date(b"not xml"), None);
}
