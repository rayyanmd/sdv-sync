uniffi::setup_scaffolding!();

pub mod backup;
pub mod cloud;
pub mod engine;
pub mod manifest;
pub mod model;
pub mod paths;
pub mod plan;
pub mod savegame;
pub mod store;
#[cfg(feature = "fake")]
pub mod testing;

/// The core crate's version (Cargo `package.version`), for the app's about line and binding checks.
#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
