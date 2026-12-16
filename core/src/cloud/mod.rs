//! Steam Cloud access: the `CloudBackend` trait, its Steam implementation and
//! (behind feature `fake`) an in-memory fake for tests.

use std::io::Read;

use async_trait::async_trait;
use sha1::{Digest, Sha1};

use crate::model::FileBlob;

#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod steam;

/// One file in Steam Cloud. `name` is the full cloud name (with `CLOUD_SAVE_PREFIX`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudFile {
    pub name: String,
    /// Lowercase hex SHA-1 of the uncompressed content.
    pub sha1_hex: String,
    pub size: u64,
    /// Unix seconds.
    pub timestamp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum CloudError {
    /// The refresh token is expired or revoked: sign in again.
    AuthExpired,
    /// A Steam Guard confirmation is needed (or the user cancelled it).
    GuardRequired,
    /// Wrong username or password on password sign-in.
    InvalidCredentials,
    Network { msg: String },
    Protocol { msg: String },
}

impl std::fmt::Display for CloudError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CloudError::AuthExpired => write!(f, "Steam session expired, sign in again"),
            CloudError::GuardRequired => write!(f, "Steam Guard confirmation required"),
            CloudError::InvalidCredentials => write!(f, "invalid Steam username or password"),
            CloudError::Network { msg } => write!(f, "network error: {msg}"),
            CloudError::Protocol { msg } => write!(f, "Steam Cloud error: {msg}"),
        }
    }
}

impl std::error::Error for CloudError {}

/// Steam Cloud operations the sync engine needs. Internal (not exported over UniFFI).
#[async_trait]
pub trait CloudBackend: Send + Sync {
    async fn list(&self) -> Result<Vec<CloudFile>, CloudError>;
    async fn download(&self, name: &str) -> Result<Vec<u8>, CloudError>;
    /// Upload `(cloud name, blob)` pairs as one batch. On any failure the batch is
    /// completed with a failure result and `Err` is returned.
    async fn upload_batch(&self, files: Vec<(String, FileBlob)>) -> Result<(), CloudError>;
}

/// Turn a downloaded HTTP body into file content: Steam sends the raw bytes when
/// `file_size == raw_file_size`, otherwise a zip archive with one entry.
pub fn decode_download(
    body: Vec<u8>,
    file_size: u32,
    raw_file_size: u32,
) -> Result<Vec<u8>, CloudError> {
    if file_size == raw_file_size {
        return Ok(body);
    }
    let protocol = |e: &dyn std::fmt::Display| CloudError::Protocol { msg: format!("unzip download: {e}") };
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(body)).map_err(|e| protocol(&e))?;
    if archive.len() != 1 {
        return Err(CloudError::Protocol {
            msg: format!("download zip has {} entries, expected 1", archive.len()),
        });
    }
    let mut entry = archive.by_index(0).map_err(|e| protocol(&e))?;
    let mut out = Vec::with_capacity(raw_file_size as usize);
    entry.read_to_end(&mut out).map_err(|e| protocol(&e))?;
    if out.len() != raw_file_size as usize {
        return Err(CloudError::Protocol {
            msg: format!("unzipped {} bytes, expected {raw_file_size}", out.len()),
        });
    }
    Ok(out)
}

pub(crate) fn sha1_bytes(bytes: &[u8]) -> Vec<u8> {
    Sha1::digest(bytes).to_vec()
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
