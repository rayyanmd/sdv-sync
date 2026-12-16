//! In-memory `CloudBackend` for tests (feature `fake`).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::{CloudBackend, CloudError, CloudFile, sha1_bytes, to_hex};
use crate::model::FileBlob;

/// Cloud names map to content. `fail_download_of` makes downloading that one name
/// fail; `fail_upload` makes every `upload_batch` fail without storing anything;
/// `fail_after_commit` stores the whole batch and then returns `Err` (Steam
/// commits per file, so a late failure can leave everything committed).
/// `timestamp` is what `list` reports for every file (0 = unknown).
#[derive(Debug, Default)]
pub struct FakeCloud {
    pub files: Mutex<HashMap<String, Vec<u8>>>,
    pub fail_download_of: Option<String>,
    pub fail_upload: bool,
    pub fail_after_commit: bool,
    pub timestamp: i64,
}

impl FakeCloud {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seed a file directly (bypasses `fail_upload`).
    pub fn insert(&self, name: &str, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert(name.to_string(), bytes);
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(name).cloned()
    }
}

#[async_trait]
impl CloudBackend for FakeCloud {
    async fn list(&self) -> Result<Vec<CloudFile>, CloudError> {
        let files = self.files.lock().unwrap();
        let mut out: Vec<CloudFile> = files
            .iter()
            .map(|(name, bytes)| CloudFile {
                name: name.clone(),
                sha1_hex: to_hex(&sha1_bytes(bytes)),
                size: bytes.len() as u64,
                timestamp: self.timestamp,
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    async fn download(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        if self.fail_download_of.as_deref() == Some(name) {
            return Err(CloudError::Network { msg: format!("fake download failure: {name}") });
        }
        self.get(name)
            .ok_or_else(|| CloudError::Protocol { msg: format!("no such cloud file: {name}") })
    }

    async fn upload_batch(&self, files: Vec<(String, FileBlob)>) -> Result<(), CloudError> {
        if self.fail_upload {
            return Err(CloudError::Network { msg: "fake upload failure".into() });
        }
        let mut stored = self.files.lock().unwrap();
        for (name, blob) in files {
            stored.insert(name, blob.bytes);
        }
        if self.fail_after_commit {
            return Err(CloudError::Network { msg: "fake failure after commit".into() });
        }
        Ok(())
    }
}
