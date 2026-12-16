use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// Text of the top-level (child of root) `<gameVersion>` element of a
/// SaveGameInfo file. `None` if missing or not XML.
pub fn read_game_version(save_game_info: &[u8]) -> Option<String> {
    let bytes = save_game_info
        .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
        .unwrap_or(save_game_info);
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0usize;
    let mut in_version = false;
    let mut text = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) => {
                depth += 1;
                if depth == 2 && e.name().as_ref() == "gameVersion" {
                    in_version = true;
                    text.clear();
                }
            }
            Event::Text(t) if in_version => text.push_str(t.as_ref()),
            Event::End(_) => {
                if in_version && depth == 2 {
                    let v = text.trim();
                    return (!v.is_empty()).then(|| v.to_string());
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => return None,
            _ => {}
        }
        buf.clear();
    }
}

fn parts(v: &str) -> Vec<u64> {
    v.trim().split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

/// True if version `a` is strictly newer than `b` (missing parts = 0).
pub fn version_newer(a: &str, b: &str) -> bool {
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}
