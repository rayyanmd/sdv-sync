use crate::manifest::SyncManifest;
use crate::model::FarmSnapshot;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Action {
    InSync,
    Download,
    Upload,
    Conflict,
}

pub fn fingerprint(f: &FarmSnapshot) -> String {
    let mut files: Vec<_> = f.files.iter().collect();
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let mut h = Sha1::new();
    for m in files {
        h.update(m.rel_path.as_bytes());
        h.update(b"\0");
        h.update(m.sha1_hex.as_bytes());
        h.update(b"\n");
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn plan(
    local: &[FarmSnapshot],
    cloud: &[FarmSnapshot],
    last: &SyncManifest,
) -> BTreeMap<String, Action> {
    let l: BTreeMap<_, _> = local.iter().map(|f| (f.farm_id.as_str(), fingerprint(f))).collect();
    let c: BTreeMap<_, _> = cloud.iter().map(|f| (f.farm_id.as_str(), fingerprint(f))).collect();
    let ids: BTreeSet<&str> = l.keys().chain(c.keys()).copied().collect();
    ids.into_iter()
        .map(|id| {
            let (lf, cf, p) = (l.get(id), c.get(id), last.farms.get(id));
            let action = match (lf, cf, p) {
                (Some(l), Some(c), _) if l == c => Action::InSync,
                (None, _, _) => Action::Download,
                (_, None, _) => Action::Upload,
                (_, _, None) => Action::Conflict,
                (Some(l), Some(c), Some(p)) => {
                    if l == p {
                        Action::Download
                    } else if c == p {
                        Action::Upload
                    } else {
                        Action::Conflict
                    }
                }
            };
            (id.to_string(), action)
        })
        .collect()
}
