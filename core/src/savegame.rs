use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// Text of the top-level (child of root) `<gameVersion>` element of a
/// SaveGameInfo file. `None` if missing or not XML.
pub fn read_game_version(save_game_info: &[u8]) -> Option<String> {
    read_top_level_text(save_game_info, "gameVersion")
}

/// The in-game date a SaveGameInfo was saved on, as "Spring 12, Year 3".
/// `None` if any part is missing or out of range.
pub fn read_save_date(save_game_info: &[u8]) -> Option<String> {
    const SEASONS: [&str; 4] = ["Spring", "Summer", "Fall", "Winter"];
    let num = |tag| read_top_level_text(save_game_info, tag)?.parse::<u32>().ok();
    let day = num("dayOfMonthForSaveGame")?;
    let year = num("yearForSaveGame")?;
    // Saved as 0..=3; accept a season name too.
    let season = read_top_level_text(save_game_info, "seasonForSaveGame")?;
    let season = match season.parse::<usize>() {
        Ok(i) => *SEASONS.get(i)?,
        Err(_) => *SEASONS.iter().find(|s| s.eq_ignore_ascii_case(&season))?,
    };
    Some(format!("{season} {day}, Year {year}"))
}

/// Trimmed text of the first child-of-root element named `tag` (BOM-safe,
/// entity and character references resolved). `None` if missing, empty or not XML.
pub fn read_top_level_text(xml: &[u8], tag: &str) -> Option<String> {
    let bytes = xml.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(xml);
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0usize;
    let mut inside = false;
    let mut text = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) => {
                depth += 1;
                if depth == 2 && e.name().as_ref() == tag {
                    inside = true;
                    text.clear();
                }
            }
            Event::Text(t) if inside => text.push_str(t.as_ref()),
            Event::GeneralRef(r) if inside => match r.resolve_char_ref().ok()? {
                Some(c) => text.push(c),
                None => text.push_str(resolve_predefined_entity(r.as_ref())?),
            },
            Event::End(_) => {
                if inside && depth == 2 {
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
