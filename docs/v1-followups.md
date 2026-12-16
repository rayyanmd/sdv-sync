# SDV Sync v1: decisions and follow-ups

Merged to `main` on 2026-12-17. This file keeps what the build process decided and deferred,
since the working notes were deleted after the merge.

## Not tested

- Overwrite round trip (PC newer day → phone, phone → PC, conflict on both sides). Skipped:
  Stardew Valley isn't installed on the PC. Tested: the first live sync (the 6 PC farms reached
  the phone and `dramaga_456667257` was uploaded), Steam login, session restore, and the
  revoked-session message.

## Decisions made during the build (with the cost if they were wrong)

- **R1** Model types are UniFFI records and enums (cost: small refactor).
- **R2** Steam Guard: the code prompt runs alongside Steam mobile-app approval, so either one works (cost: login UX rework).
- **R3** Live tests read `STEAM_USER`/`STEAM_REFRESH_TOKEN` or `.steam-token`, and are skipped otherwise (cost: none).
- **R4** `SteamCloud::delete_file` exists only for live-test cleanup (cost: none).
- **R5** `CloudBackend` stays internal. Kotlin gets `SyncEngine(SteamCloud, …)`, and tests use `with_backend` (cost: binding tweak).
- **R6** The live upload test sends a 2-file batch inside the throwaway `SdvSyncTest_1` farm and then deletes it. Run once with approval (cost: none).
- **R7** The manifest stores a phone fingerprint and a cloud fingerprint per farm. The three-way planner compares each side against its own base (cost: planner rework).
- **R8** No reconnect logic. The app makes a fresh Steam login and engine for every preview or sync (cost: about 1 s extra login per action).
- **R9** `write_farm_atomic` replaces a farm's direct files and keeps nested folders. Listings fail rather than come back partial. The engine runs off the main thread (cost: store rework).
- **R11–R14, R16** The user's hands were needed for the on-phone checks (folder picker, farm rewrite, Steam login/revoke, live sync). Agents did everything else.
- **R15** HTTPS verifies against bundled Mozilla roots (`webpki-roots`), not Android's system trust store. This fixed the login crash ("rustls-platform-verifier not initialized") (cost: user-installed CAs and TLS-intercepting proxies aren't trusted).
- **R17** (superseded) Leaving the screen mid-sync was first left as-is. The fix now runs the sync with `NonCancellable`, because Steam commits file by file.
- **Parked** Reverse case-twin: a phone farm `bob_1` uploads while the cloud has `Bob_1`, and Windows may merge them. Stardew ids (`name_uniqueid`) don't produce this on their own (cost: a PC-side overwrite in that rare case).

## Deferred minor issues (none risk data loss per the final review)

Core:
- If a commit fails partway through an upload batch, the files after it are not marked failed.
- `FakeCloud` timestamps are always 0 (test only).
- Backups: a failed prune returns an error after the backup succeeded; partial backup folders count toward the 5 kept; two backups in the same second merge.
- Version gate (off for Cinderbox): non-numeric version parts parse as 0; a missing SaveGameInfo fails open; `SaveTooNew` aborts the whole sync.
- A download doesn't re-check the phone copy just before overwriting it (backed up anyway).
- Test gaps around `SaveTooNew` and the manifest.
- Case twins: a KeepPhone choice on a case-twin conflict is always skipped, so the conflict reappears; same-pass read-after-overwrite (backed up).
- Resolutions are keyed only by farm id; no manifest fsync or corrupt-file recovery; no check that a download includes `<farm>/<farm>`; upload no-backup race if a cloud farm appears mid-sync.

Android build:
- Cargo output paths are wired implicitly; `uniffi-bindgen` compiles the whole core for the host; no `-P 30`; machine-specific cargo path input.
- No `distributionSha256Sum` in the Gradle wrapper; cargo-ndk is not version-pinned; build noise; no `jvmToolchain(21)` guard.
- Debug and release builds rebuild the Rust crate each time they alternate.

Folder store:
- Recovery after a crash mid-swap is lazy: the farm stays hidden as `.sdvsync-old-*` until its next write. A "X (1)" name after a failed restore isn't recovered. Stale `.sdvsync-old-*` folders can pile up.
- `FileNotFoundException` during a write is reported as NotFound rather than Io.
- Every read lists the whole tree (slow with many farms).
- The `failOnWrite`/`writeFailure` test hook lives in the production constructor (plan-mandated).

Login and main screen:
- A race in the Guard prompt if sign-in is cancelled mid-prompt; no "retry saved session" button after a network error.
- Instrumented tests use the real prefs and Keystore alias, so running them signs the app out.
- No unit tests for `LoginViewModel` token-save or AuthExpired paths.
- The "Synced" banner is lost if the follow-up reload hits AuthExpired. The list goes stale after a failed sync until Refresh.
- Single Keystore and SAF calls run on the main thread. A `FolderStore` constructor exception can still crash the app.
- A sync confirmed while busy is silently ignored.
- Each sync makes two Steam logins (sync, then reload).
- `MainViewModel.kt` mixes the SAF and Steam factory code (~300 lines). `LoginViewModel.restore()` is unused. `signedInUser` is stale after the session expires.
- Test gaps: `treeUri` is null under the fake; no stale-resolution filter test; no fresh-engine-per-action test.

Fixed before merge (were deferred, now done): HTTP timeouts; download SHA-1 checks; Revoked → session expired;
wrong password → InvalidCredentials; per-side manifest base; `SyncError::Local`; Keystore errors no
longer crash; JVM `Error` in a store callback reports as failure; dot files inside farms; conflict
dialog shows in-game dates; a sync finishes even if the screen closes.

## v2 (from the plan)

Play Store Stardew Valley via Shizuku: see "Deferred to v2" in `docs/superpowers/plans/2026-12-16-sdv-sync.md`.
