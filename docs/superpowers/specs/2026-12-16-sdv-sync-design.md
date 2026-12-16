# SDV Sync — Design

**Date:** 2026-12-16

## Goal

An Android app that keeps Stardew Valley saves in sync, in both directions, between the user's Steam Cloud and Stardew Valley on the phone. **v1 supports Cinderbox only**; the Play Store app (with Shizuku) is v2. Targets:

- **Native** (v2): the official Play Store app, `com.chucklefish.stardewvalley`
- **Cinderbox**: the third-party launcher that runs the PC build plus SMAPI on Android (package `com.game.cinderbox`; saves in shared storage at `/storage/emulated/0/StardewValley/desktop/Saves`, confirmed on the test phone 2026-12-16)

## Decisions

| Topic | Decision |
|---|---|
| Language / framework | **Rust core** (Steam protocol, Cloud transfer, sync logic) + **Kotlin / Jetpack Compose** shell (UI, Shizuku, SAF, Keystore). Bridge: **UniFFI**. Build: **cargo-ndk**. |
| Steam access | In-app login through Steam's client protocol (`steam-vent` crate). Username + password + Steam Guard on first login, then a refresh token kept encrypted with the Android Keystore. The password is never stored. |
| Steam app | Stardew Valley, app ID `413150` |
| Sync direction | Two-way, using a three-way comparison against the state recorded at the last sync |
| Conflicts | If both sides changed the same farm since the last sync, nothing is overwritten automatically. The user chooses Keep Cloud or Keep Phone. |
| File access | Two modes. **Shizuku**: direct read/write of `Android/data/<pkg>/files/Saves`; the default for Native. **Folder**: a SAF folder the user picks once. For Cinderbox this is its real saves folder, so sync is fully automatic with no Shizuku; it's the default for Cinderbox. For Native without Shizuku it is an export folder, and the user moves files by hand. |
| Safety | Back up a farm before every overwrite on either side; keep the last 5 backups per farm in app-private storage |
| Save format | Copy files byte-for-byte, with no conversion. Block a transfer when the save's `gameVersion` is newer than the target game's version. |

## Non-goals

For v1: the Play Store app and Shizuku. Always: editing save files, multiple Steam accounts, iOS, background or scheduled sync (manual "Sync" button only in v1), GOG Galaxy cloud.
