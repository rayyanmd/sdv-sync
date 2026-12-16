# Dev setup (lean Android toolchain)

No Android Studio and no emulator. Command-line SDK tools only; every instrumented
test and manual check runs on a physical arm64 phone over USB or wireless `adb`.

## Verified versions (2026-12-16)

| Component | Version |
|---|---|
| JDK | Temurin 21.0.13 (selected via `JAVA_HOME`; the system Java is not used for Gradle) |
| Android SDK root | `/opt/homebrew/share/android-commandlinetools` |
| platform-tools | 37.0.3 |
| platforms | `android-35` |
| build-tools | 35.0.0 |
| NDK | 27.2.12479018 |
| Rust target | `aarch64-linux-android` |
| cargo-ndk | 4.1.2 |

The SDK packages are exactly `platform-tools`, `platforms;android-35`,
`build-tools;35.0.0`, `ndk;27.2.12479018`; nothing else. `android/gradle.properties`
sets `android.builder.sdkDownload=false` so the Gradle build never downloads more.

Gradle-side versions (pinned in `android/`):

| Component | Version | Why |
|---|---|---|
| Gradle wrapper | 9.4.1 | AGP 8.13 is not compatible with Gradle 9.6+ (removed internal API) |
| Android Gradle Plugin | 8.13.2 | AGP 9.x requires build-tools >= 36.0.0, which is not in the SDK set above |
| Kotlin (android + compose compiler plugins) | 2.5.0 | |
| Compose BOM | 2026.06.01 (Compose 1.11) | newer BOMs (2026.08+) need compileSdk 37 |
| activity-compose | 1.10.1 | builds against compileSdk 35 |
| JNA | 5.14.0 (`@aar`) | UniFFI runtime |
| kotlinx-coroutines-android | 1.10.2 | UniFFI async functions |

compileSdk / targetSdk 35, minSdk 30, `buildToolsVersion = "35.0.0"`, `ndkVersion = "27.2.12479018"`.
Gradle prints a harmless "SDK XML version 4" warning (newer sdkmanager than AGP 8.13).

## Install

```sh
brew install --cask temurin@21 android-commandlinetools

export JAVA_HOME=$(/usr/libexec/java_home -v 21)
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
export PATH="$ANDROID_HOME/platform-tools:$PATH"

sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018"

rustup target add aarch64-linux-android
cargo install cargo-ndk
```

Put the three `export` lines in your shell profile (or prefix every Gradle command
with them).

Optional, to shrink `target/`: in `~/.cargo/config.toml` set

```toml
[profile.dev]
debug = 0
```

Check the SDK stays small: `du -sh $ANDROID_HOME` should be under 5 GB.

## Phone (adb)

Only a physical arm64 phone is used (the Rust core is built for `arm64-v8a` only).

1. On the phone: Settings > About phone > tap Build number 7 times, then
   Developer options > USB debugging on.
2. Plug in over USB and accept the RSA prompt on the phone.
3. `adb devices` must list the phone as `device` (not `unauthorized`; if it says
   `unauthorized`, re-accept the prompt or revoke USB debugging authorisations and retry).

Wireless instead of USB: Developer options > Wireless debugging > Pair device with
pairing code, then

```sh
adb pair <ip>:<pairing-port>     # enter the 6-digit code
adb connect <ip>:<port>
adb devices
```

With more than one device attached, set `ANDROID_SERIAL=<serial>` before running Gradle.

## Build and test

```sh
cd android
./gradlew assembleDebug                 # also runs :app:cargoBuild (Rust .so + Kotlin bindings)
./gradlew connectedDebugAndroidTest     # installs and runs instrumented tests on the phone
```

`:app:cargoBuild` (a dependency of `preBuild`) runs
`cargo ndk -t arm64-v8a -o app/src/main/jniLibs build --release -p sdv_sync_core`, then
`cargo run -p sdv_sync_core --features bindgen --bin uniffi-bindgen -- generate --library app/src/main/jniLibs/arm64-v8a/libsdv_sync_core.so --language kotlin --out-dir app/build/generated/uniffi`.
The `bindgen` feature turns on uniffi's CLI for the `uniffi-bindgen` binary only; the
Android library is built without it.

Rust tests (host): `cargo test -p sdv_sync_core --features fake`. Never run
`cargo test -- --ignored` casually: those tests use a real Steam account.
