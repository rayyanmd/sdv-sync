//! The phone-side save folder, implemented in Kotlin (`FolderStore`).

use crate::model::FileBlob;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum StoreError {
    PermissionDenied,
    NotFound,
    Io { msg: String },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::PermissionDenied => write!(f, "permission denied on the saves folder"),
            StoreError::NotFound => write!(f, "file not found in the saves folder"),
            StoreError::Io { msg } => write!(f, "saves folder I/O error: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// A Kotlin callback that throws something other than `StoreError`.
impl From<uniffi::UnexpectedUniFFICallbackError> for StoreError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        StoreError::Io { msg: e.reason }
    }
}

/// The phone's saves folder (one subfolder per farm).
///
/// Contract for implementations (Kotlin `FolderStore`):
/// - Failures are reported only by returning `StoreError`; any other exception
///   reaches Rust as `StoreError::Io`.
/// - The engine calls these methods synchronously from inside `preview`/`sync`,
///   so Kotlin must call `preview`/`sync` off the main thread
///   (`Dispatchers.IO`).
#[uniffi::export(callback_interface)]
pub trait LocalStore: Send + Sync {
    /// Every file as a rel path `"<farm>/<file>"`, e.g. `"Bob_123/SaveGameInfo"`.
    /// Must return `Err` if any part of the folder can't be listed, never a
    /// partial list: a farm missing from the list is treated as absent and may
    /// be overwritten from the cloud.
    fn list_files(&self) -> Result<Vec<String>, StoreError>;
    fn read(&self, rel_path: String) -> Result<Vec<u8>, StoreError>;
    /// Replace the farm folder's direct files with exactly `files`, all or
    /// nothing (write to a temp dir, then rename). Nested subdirectories of the
    /// farm folder must be left in place.
    fn write_farm_atomic(&self, farm_id: String, files: Vec<FileBlob>) -> Result<(), StoreError>;
    /// `Ok(None)` when it can't tell (Folder mode).
    fn is_game_running(&self) -> Result<Option<bool>, StoreError>;
}
