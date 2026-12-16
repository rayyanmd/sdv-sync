# Steam Cloud notes (Task 1 spike, verified 2026-12-16)

Spike: `core/examples/cloud_spike.rs`. Run it from the repo root with `cargo run -p sdv_sync_core --example cloud_spike`.

## Library

- `steam-vent = "0.5.0"`, `steam-vent-proto-steam = "0.5.2"`. The cloud protos are already generated in `steam_vent_proto_steam::steammessages_cloud_steamclient`. No vendored proto and no `build.rs` needed.
- HTTP: `reqwest 0.13` with `default-features = false, features = ["rustls"]`.

## Login

- First login: `Connection::login(&servers, user, pass, FileGuardDataStore::user_cache(), ConsoleAuthConfirmationHandler::default().or(DeviceConfirmationHandler))`. The Steam mobile app approval worked ("device code").
- `connection.access_token()` after a password login returns the **refresh token** (about 500 chars). steam-vent sends the refresh token in the logon.
- Later logins: `Connection::access(&servers, user, refresh_token)` → no password, no Guard. **Verified.**
- On Android, `FileGuardDataStore::user_cache()` must be replaced with a store under the app's `filesDir` (or an in-memory store), because there's no user cache dir.

## Cloud filenames

```
CLOUD_SAVE_PREFIX = "%WinAppDataRoaming%StardewValley/Saves/"
```

Observed in the real cloud (27 files, `platforms_to_sync = ["All"]`):
- `<prefix><Farm>_<id>/<Farm>_<id>`, `…_old`, `SaveGameInfo`, `SaveGameInfo_old`
- Extra files that must sync byte-for-byte like any other: `<Farm>_<id>_SVEMERG` (a mod emergency save), `<Farm>_<id> - Copy` (**spaces in the filename**)
- A root-level `<prefix>.DS_Store`, which is not a farm. It must be ignored (no `<farm>/<file>` shape).
- `file_sha` is lowercase hex SHA-1 of the uncompressed content. `timestamp` is unix seconds.

## RPCs

| Purpose | Request type | Method |
|---|---|---|
| List | `CCloud_EnumerateUserFiles_Request { appid, extended_details: true, count: 500, start_index }` | `Cloud.EnumerateUserFiles#1`; page until `files.len() >= total_files` |
| Download | `CCloud_ClientFileDownload_Request { appid, filename }` | `Cloud.ClientFileDownload#1` → GET `http(s)://{url_host}{url_path}` with `request_headers` |

**Download body:** when `raw_file_size != file_size`, the body is a **zip archive with one entry**; inflate it (`zip` crate). Verified: 8290 bytes → 60517-byte XML with a UTF-8 BOM. `encrypted` was false.

## Upload (not yet run against the real cloud)

`Cloud.BeginAppUploadBatch#1` (`CCloud_BeginAppUploadBatch_Request`) → for each file `Cloud.ClientBeginFileUpload#1` (`appid, file_size, raw_file_size, file_sha, time_stamp, filename, upload_batch_id`). Upload uncompressed: `file_size == raw_file_size`, `file_sha` = SHA-1 bytes. Then HTTP each `block_requests[]` (method, host, path, headers, `block_offset`/`block_length` or `explicit_body_data`) → `Cloud.ClientCommitFileUpload#1 { transfer_succeeded, appid, file_sha, filename }` → `Cloud.CompleteAppUploadBatchBlocking#1 { appid, batch_id, batch_eresult }`.

The first real upload must go to a throwaway test farm, never one of the user's real farms. This is pinned as the first live test in Task 3.
