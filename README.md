# SDV Sync

An Android app that syncs Stardew Valley saves both ways between your **Steam Cloud** and
**[Cinderbox](https://play.google.com/store/apps/details?id=com.game.cinderbox)**, the launcher
that runs the PC version of Stardew Valley (with SMAPI) on Android.

Play on your PC, tap **Sync** on your phone, and continue the same farm in Cinderbox. Then sync
again and pick it back up on the PC.

> **Status: v1, personal project.** It works on the author's phone (Android 17) and Steam
> account. The first live sync, Steam login and session handling have been checked on a
> real device. A sync that *replaces* an existing save has only been tested automatically, not
> against real saves. Back up your saves before relying on it. This is not affiliated with
> ConcernedApe, Valve or Cinderbox.

## What it does

- **Signs in to Steam** with your username, password and Steam Guard (code or mobile-app
  approval). Only a refresh token is kept, encrypted with an Android Keystore AES-256-GCM key.
  Your password is never stored.
- **Reads Cinderbox's saves folder** (`StardewValley/desktop/Saves`) through the Android folder
  picker. Shizuku and root are not needed.
- **Shows each farm's status** before anything changes: *In sync*, *Will download*,
  *Will upload* or *Conflict*.
- **Syncs both ways** with a three-way comparison against the last sync:
  - A farm that exists on only one side is copied to the other.
  - A farm changed on one side only is copied in that direction.
  - A farm changed on **both** sides is a **conflict**. Nothing is overwritten until you choose
    *Keep Steam Cloud* or *Keep Phone*. The dialog shows both copies' in-game dates to help you
    choose.

## Safety

- **Backups:** the app backs up a farm before every overwrite, on either side, and keeps the
  last 5 backups per farm in app-private storage. To get one back, see
  [docs/dev-setup.md](docs/dev-setup.md).
- **No deletions:** deleting a farm on one side never deletes it on the other.
- **Exact copies:** files are copied byte for byte and never converted. Downloads are checked
  against Steam's SHA-1 before they're written.
- **No half-written farms:**
  - On the phone, a farm is written to a temporary folder first and swapped in only once
    complete.
  - On Steam Cloud, files are committed only after every file of the farm has uploaded.
- **Close Cinderbox first.** The app asks you to before every sync, because the game rewrites
  saves while it runs.

## Using it

1. Install the app (build it yourself; see below).
2. Sign in to Steam.
3. Tap **Choose Cinderbox saves folder** and pick `StardewValley/desktop/Saves`.
4. Check the farm list, close Cinderbox, and tap **Sync**.

## How it's built

| Part | What |
|---|---|
| `core/` | Rust: Steam Cloud client (built on [`steam-vent`](https://crates.io/crates/steam-vent)), three-way planner, backups and the sync engine. Exposed to Kotlin through [UniFFI](https://mozilla.github.io/uniffi-rs/). |
| `android/` | Kotlin and Jetpack Compose: login screen, Keystore token storage, the Cinderbox folder store over the Storage Access Framework, and the main sync screen. |
| `docs/` | Dev setup, Steam Cloud protocol notes, the design spec and plan, and [v1 decisions and follow-ups](docs/v1-followups.md). |

## Building

You need macOS or Linux, JDK 21, the Android command-line SDK tools and NDK, Rust with the
`aarch64-linux-android` target, and `cargo-ndk`. No Android Studio is needed.
[docs/dev-setup.md](docs/dev-setup.md) has the exact versions and install commands.

```sh
# Rust core tests (offline; uses a fake Steam Cloud)
cargo test -p sdv_sync_core --features fake

cd android
./gradlew testDebugUnitTest          # JVM unit tests
./gradlew assembleDebug              # builds the Rust library and the APK (arm64-v8a only)
./gradlew installDebug               # installs on a connected phone
./gradlew connectedDebugAndroidTest  # on-device tests (signs the app out of Steam)
```

Tests marked `#[ignore]` in `core/tests/cloud_live.rs` talk to a real Steam account. Don't run
them casually.

## Limitations and plans

- v1 supports **Cinderbox only**, on **arm64** phones.
- Sync is manual (a button). There is no background sync.
- v2 plans support for the official Play Store version of Stardew Valley through Shizuku. See
  "Deferred to v2" in the [plan](docs/superpowers/plans/2026-12-16-sdv-sync.md).
- Known minor issues are listed in [docs/v1-followups.md](docs/v1-followups.md).
