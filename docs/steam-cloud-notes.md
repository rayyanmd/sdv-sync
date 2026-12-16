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

## Upload (verified 2026-12-16, Task 3 `live_upload_roundtrip_test_farm`)

Implemented in `core/src/cloud/steam.rs` (`SteamCloud::upload_batch`). Verified end to end against the real cloud with the throwaway file `<prefix>SdvSyncTest_1/SaveGameInfo` (18 bytes, `b"<?xml sdvsync test"`): upload, list shows the right `file_sha` and size, download returns the same bytes, delete, list no longer shows it (27 files before and after).

1. `Cloud.BeginAppUploadBatch#1` `{ appid, machine_name: "sdv-sync", files_to_upload: [names], files_to_delete: [] }` → `batch_id`.
2. Per file, `Cloud.ClientBeginFileUpload#1` `{ appid, file_size, raw_file_size (equal: uncompressed), file_sha (20 raw SHA-1 bytes), time_stamp (unix s), filename, cell_id: connection.cell_id(), can_encrypt: false, is_shared_file: false, upload_batch_id }`. `platforms_to_sync` left unset. A `DuplicateRequest` error (Steam already holds identical content) is treated as done for that file (not exercised live).
3. Each `block_requests[]`: HTTP `http_method` (EHTTPMethod 1 GET, 2 HEAD, 3 POST, 4 PUT, 5 DELETE) to `http(s)://{url_host}{url_path}` with `request_headers`; body = `explicit_body_data` if set, else `bytes[block_offset .. block_offset + block_length]`. Non-2xx = failure.
4. `Cloud.ClientCommitFileUpload#1` `{ transfer_succeeded, appid, file_sha, filename }` → `file_committed` must be true. `SteamCloud` sends the commits only after every file in the batch has transferred; after a failed transfer it sends `transfer_succeeded: false` for every begun file instead.
5. `Cloud.CompleteAppUploadBatchBlocking#1` `{ appid, batch_id, batch_eresult: 1 (OK) }`; on any failure `batch_eresult: 2 (Fail)` and the error is returned.

Caveat: Steam commits per file. Deferring commits means a dropped connection during transfers commits nothing, but a failure during the commit phase itself (rare: small RPCs after all data is sent) can leave earlier files of the batch committed; the failed batch result does not roll them back. The multi-file ordering (all begins/PUTs, then all commits) was **verified live on 2026-12-16** with a 2-file batch (`SdvSyncTest_1/SaveGameInfo` + `SdvSyncTest_1/SdvSyncTest_1`): both listed with the right SHA-1 and size, downloaded byte-identical, then deleted (27 cloud files before and after).

## Delete

`Cloud.ClientDeleteFile#1` `{ appid, filename, is_explicit_delete: true }` (`SteamCloud::delete_file`). Verified on the test file only. Not part of `CloudBackend`; the sync never deletes.

## Errors

steam-vent's `service_method` turns a non-OK header `eresult` into `NetworkError::ApiError(EResult)`. A malformed refresh token (e.g. `"x"`) fails locally in `Connection::access` with `ConnectionError::AccessToken(Malformed)`; it and `AccessDenied`/`InvalidPassword`/`Expired` on token logon map to `CloudError::AuthExpired`.
