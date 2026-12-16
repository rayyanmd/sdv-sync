//! UniFFI bindings generator, used by the Android build (`:app:cargoBuild`).
//! Run with `cargo run -p sdv_sync_core --features bindgen --bin uniffi-bindgen -- generate ...`.
fn main() {
    uniffi::uniffi_bindgen_main()
}
