//! Test-only UniFFI exports (feature `fake`, enabled for the debug app build
//! only): lets instrumented tests drive `SyncEngine` -> `FolderStore` through the
//! real bindings without Steam.

use std::sync::Arc;

use crate::cloud::CloudBackend;
use crate::cloud::fake::FakeCloud;
use crate::engine::SyncEngine;
use crate::paths::rel_to_cloud_name;
use crate::store::LocalStore;

/// An in-memory Steam Cloud, addressed by save rel path (`"<farm>/<file>"`).
#[derive(uniffi::Object, Default)]
pub struct FakeSteamCloud {
    inner: Arc<FakeCloud>,
}

#[uniffi::export]
impl FakeSteamCloud {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    pub fn put(&self, rel_path: String, bytes: Vec<u8>) {
        self.inner.insert(&rel_to_cloud_name(&rel_path), bytes);
    }

    pub fn get(&self, rel_path: String) -> Option<Vec<u8>> {
        self.inner.get(&rel_to_cloud_name(&rel_path))
    }
}

#[uniffi::export]
impl SyncEngine {
    /// Like `new`, over a `FakeSteamCloud` instead of Steam.
    #[uniffi::constructor]
    pub fn with_fake_cloud(
        cloud: Arc<FakeSteamCloud>,
        store: Box<dyn LocalStore>,
        manifest_path: String,
        backup_dir: String,
    ) -> Arc<Self> {
        let backend: Arc<dyn CloudBackend> = cloud.inner.clone();
        Self::with_backend(backend, store, manifest_path, backup_dir, None)
    }
}
