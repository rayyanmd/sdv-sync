//! `SteamCloud`: the real `CloudBackend`, built on steam-vent. Protocol details
//! are in `docs/steam-cloud-notes.md`.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use steam_vent::auth::{
    AuthConfirmationHandler, ConfirmationAction, ConfirmationMethod, DeviceConfirmationHandler,
    GuardDataStore, GuardTokenType, UserProvidedAuthConfirmationHandler,
};
use steam_vent::{
    Connection, ConnectionError, ConnectionTrait, DiscoverOptions, EResult, LoginError, NetworkError, ServerList,
};
use steam_vent_proto_steam::steammessages_cloud_steamclient::{
    CCloud_BeginAppUploadBatch_Request, CCloud_ClientBeginFileUpload_Request,
    CCloud_ClientCommitFileUpload_Request, CCloud_ClientDeleteFile_Request,
    CCloud_ClientFileDownload_Request, CCloud_CompleteAppUploadBatch_Request,
    CCloud_EnumerateUserFiles_Request, ClientCloudFileUploadBlockDetails,
};

use super::{CloudBackend, CloudError, CloudFile, decode_download, sha1_bytes, to_hex};
use crate::model::FileBlob;

const APP_ID: u32 = 413150;
const MACHINE_NAME: &str = "sdv-sync";
const PAGE_SIZE: u32 = 500;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Which Steam Guard code the user must type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GuardKind {
    Email,
    Authenticator,
}

/// Asks the user for a Steam Guard code. Called on a blocking thread, so it may
/// block until the user answers. `None` means the user cancelled.
#[uniffi::export(callback_interface)]
pub trait GuardPrompt: Send + Sync {
    fn ask_code(&self, kind: GuardKind) -> Option<String>;
}

/// A logged-in Steam connection scoped to Stardew Valley's Steam Cloud.
///
/// The connection is not re-established after it drops. Callers build a fresh
/// `SteamCloud` with `login_token` (and a fresh `SyncEngine` on it) for each
/// preview/sync.
#[derive(uniffi::Object)]
pub struct SteamCloud {
    conn: Connection,
    refresh_token: String,
    http: reqwest::Client,
}

#[uniffi::export]
impl SteamCloud {
    /// First sign-in. Steam Guard is satisfied either by approving the login in
    /// the Steam mobile app or by typing the code asked for through `guard`.
    #[uniffi::constructor(async_runtime = "tokio")]
    pub async fn login_password(
        user: String,
        pass: String,
        guard: Box<dyn GuardPrompt>,
    ) -> Result<Arc<SteamCloud>, CloudError> {
        let servers = discover().await?;
        let handler = PromptHandler { guard: Arc::from(guard) }.or(DeviceConfirmationHandler);
        let conn = Connection::login(&servers, &user, &pass, MemoryGuardStore::default(), handler)
            .await
            .map_err(map_password_login_error)?;
        let refresh_token = conn
            .access_token()
            .ok_or_else(|| CloudError::Protocol { msg: "login returned no refresh token".into() })?
            .to_string();
        Ok(Arc::new(Self::new(conn, refresh_token)?))
    }

    /// Later sign-ins with the stored refresh token (no password, no Guard).
    #[uniffi::constructor(async_runtime = "tokio")]
    pub async fn login_token(user: String, refresh_token: String) -> Result<Arc<SteamCloud>, CloudError> {
        let servers = discover().await?;
        let conn = Connection::access(&servers, &user, &refresh_token)
            .await
            .map_err(map_token_login_error)?;
        Ok(Arc::new(Self::new(conn, refresh_token)?))
    }

    /// The refresh token to store (encrypted) for `login_token`.
    pub fn refresh_token(&self) -> String {
        self.refresh_token.clone()
    }
}

impl SteamCloud {
    fn new(conn: Connection, refresh_token: String) -> Result<Self, CloudError> {
        Ok(SteamCloud { conn, refresh_token, http: http_client(CONNECT_TIMEOUT, READ_TIMEOUT)? })
    }

    /// Delete one cloud file (`Cloud.ClientDeleteFile#1`). Not part of
    /// `CloudBackend`: the sync never propagates deletions. Used for test cleanup.
    pub async fn delete_file(&self, name: &str) -> Result<(), CloudError> {
        self.conn
            .service_method(CCloud_ClientDeleteFile_Request {
                appid: Some(APP_ID),
                filename: Some(name.to_string()),
                is_explicit_delete: Some(true),
                ..Default::default()
            })
            .await
            .map_err(|e| net_err("ClientDeleteFile", e))?;
        Ok(())
    }

    async fn begin_batch(&self, names: Vec<String>) -> Result<u64, CloudError> {
        let resp = self
            .conn
            .service_method(CCloud_BeginAppUploadBatch_Request {
                appid: Some(APP_ID),
                machine_name: Some(MACHINE_NAME.into()),
                files_to_upload: names,
                files_to_delete: Vec::new(),
                ..Default::default()
            })
            .await
            .map_err(|e| net_err("BeginAppUploadBatch", e))?;
        if !resp.has_batch_id() {
            return Err(CloudError::Protocol { msg: "BeginAppUploadBatch returned no batch_id".into() });
        }
        Ok(resp.batch_id())
    }

    async fn complete_batch(&self, batch_id: u64, eresult: EResult) -> Result<(), CloudError> {
        self.conn
            .service_method(CCloud_CompleteAppUploadBatch_Request {
                appid: Some(APP_ID),
                batch_id: Some(batch_id),
                batch_eresult: Some(eresult as u32),
                ..Default::default()
            })
            .await
            .map_err(|e| net_err("CompleteAppUploadBatchBlocking", e))?;
        Ok(())
    }

    /// Begin one file's upload within a batch and send its blocks, without
    /// committing. Returns the SHA-1 to commit, or `None` when Steam already
    /// has identical content. A failed transfer is committed as failed here.
    async fn transfer_one(&self, batch_id: u64, name: &str, blob: &FileBlob) -> Result<Option<Vec<u8>>, CloudError> {
        let size = u32::try_from(blob.bytes.len())
            .map_err(|_| CloudError::Protocol { msg: format!("{name} is too large") })?;
        let sha = sha1_bytes(&blob.bytes);
        let begin = self
            .conn
            .service_method(CCloud_ClientBeginFileUpload_Request {
                appid: Some(APP_ID),
                file_size: Some(size),
                raw_file_size: Some(size),
                file_sha: Some(sha.clone()),
                time_stamp: Some(blob.mtime_unix.max(0) as u64),
                filename: Some(name.to_string()),
                // All platforms (the proto default 0xFFFFFFFF), sent explicitly so
                // the file stays visible to the PC game whatever Steam assumes
                // for an absent field.
                platforms_to_sync: Some(u32::MAX),
                cell_id: Some(self.conn.cell_id()),
                can_encrypt: Some(false),
                is_shared_file: Some(false),
                upload_batch_id: Some(batch_id),
                ..Default::default()
            })
            .await;
        let begin = match begin {
            Ok(b) => b,
            // Usually means Steam already stores exactly this content. Only skip
            // the file when the listing confirms that.
            Err(NetworkError::ApiError(EResult::DuplicateRequest)) => {
                let listing = self.list().await?;
                return if duplicate_confirmed(&listing, name, &to_hex(&sha)) {
                    Ok(None)
                } else {
                    Err(CloudError::Protocol {
                        msg: format!("ClientBeginFileUpload: Steam returned DuplicateRequest for {name}, but the cloud does not hold this content"),
                    })
                };
            }
            Err(e) => return Err(net_err("ClientBeginFileUpload", e)),
        };
        let mut transfer = if begin.encrypt_file() {
            Err(CloudError::Protocol { msg: "Steam asked for an encrypted upload".into() })
        } else {
            Ok(())
        };
        for block in &begin.block_requests {
            if transfer.is_err() {
                break;
            }
            transfer = self.put_block(block, &blob.bytes).await;
        }
        if let Err(e) = transfer {
            let _ = self.commit_one(name, sha, false).await;
            return Err(e);
        }
        Ok(Some(sha))
    }

    async fn commit_one(&self, name: &str, sha: Vec<u8>, succeeded: bool) -> Result<(), CloudError> {
        let commit = self
            .conn
            .service_method(CCloud_ClientCommitFileUpload_Request {
                transfer_succeeded: Some(succeeded),
                appid: Some(APP_ID),
                file_sha: Some(sha),
                filename: Some(name.to_string()),
                ..Default::default()
            })
            .await
            .map_err(|e| net_err("ClientCommitFileUpload", e))?;
        if succeeded && !commit.file_committed() {
            return Err(CloudError::Protocol { msg: format!("Steam did not commit {name}") });
        }
        Ok(())
    }

    async fn put_block(&self, block: &ClientCloudFileUploadBlockDetails, bytes: &[u8]) -> Result<(), CloudError> {
        let body = if block.has_explicit_body_data() {
            block.explicit_body_data().to_vec()
        } else {
            let start = block.block_offset() as usize;
            let end = start + block.block_length() as usize;
            bytes
                .get(start..end)
                .ok_or_else(|| CloudError::Protocol { msg: format!("block {start}..{end} out of range") })?
                .to_vec()
        };
        // EHTTPMethod: 1 GET, 2 HEAD, 3 POST, 4 PUT, 5 DELETE.
        let method = match block.http_method() {
            1 => reqwest::Method::GET,
            2 => reqwest::Method::HEAD,
            3 => reqwest::Method::POST,
            4 => reqwest::Method::PUT,
            5 => reqwest::Method::DELETE,
            m => return Err(CloudError::Protocol { msg: format!("unknown upload http_method {m}") }),
        };
        let scheme = if block.use_https() { "https" } else { "http" };
        let url = format!("{scheme}://{}{}", block.url_host(), block.url_path());
        let mut req = self.http.request(method, &url).body(body);
        for h in &block.request_headers {
            req = req.header(h.name(), h.value());
        }
        let resp = req.send().await.map_err(http_err)?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(CloudError::Network { msg: format!("upload block HTTP {status}: {text}") });
        }
        Ok(())
    }
}

#[async_trait]
impl CloudBackend for SteamCloud {
    async fn list(&self) -> Result<Vec<CloudFile>, CloudError> {
        let mut files = Vec::new();
        loop {
            let resp = self
                .conn
                .service_method(CCloud_EnumerateUserFiles_Request {
                    appid: Some(APP_ID),
                    extended_details: Some(true),
                    count: Some(PAGE_SIZE),
                    start_index: Some(files.len() as u32),
                    ..Default::default()
                })
                .await
                .map_err(|e| net_err("EnumerateUserFiles", e))?;
            let total = resp.total_files() as usize;
            let n = resp.files.len();
            files.extend(resp.files.into_iter().map(|f| CloudFile {
                name: f.filename().to_string(),
                sha1_hex: f.file_sha().to_ascii_lowercase(),
                size: u64::from(f.file_size()),
                timestamp: f.timestamp() as i64,
            }));
            if n == 0 || files.len() >= total {
                break;
            }
        }
        Ok(files)
    }

    async fn download(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        let dl = self
            .conn
            .service_method(CCloud_ClientFileDownload_Request {
                appid: Some(APP_ID),
                filename: Some(name.to_string()),
                ..Default::default()
            })
            .await
            .map_err(|e| net_err("ClientFileDownload", e))?;
        if dl.url_host().is_empty() {
            return Err(CloudError::Protocol { msg: format!("no download URL for {name}") });
        }
        if dl.encrypted() {
            return Err(CloudError::Protocol { msg: format!("{name} is encrypted") });
        }
        let scheme = if dl.use_https() { "https" } else { "http" };
        let url = format!("{scheme}://{}{}", dl.url_host(), dl.url_path());
        let mut req = self.http.get(&url);
        for h in &dl.request_headers {
            req = req.header(h.name(), h.value());
        }
        let body = req
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(http_err)?
            .bytes()
            .await
            .map_err(http_err)?
            .to_vec();
        decode_download(body, dl.file_size(), dl.raw_file_size())
    }

    async fn upload_batch(&self, files: Vec<(String, FileBlob)>) -> Result<(), CloudError> {
        if files.is_empty() {
            return Ok(());
        }
        let batch_id = self.begin_batch(files.iter().map(|(n, _)| n.clone()).collect()).await?;
        // Transfer every file first and commit only once all transfers succeeded,
        // so a dropped connection mid-batch commits nothing.
        let mut pending = Vec::with_capacity(files.len());
        for (name, blob) in &files {
            match self.transfer_one(batch_id, name, blob).await {
                Ok(Some(sha)) => pending.push((name.as_str(), sha)),
                Ok(None) => {}
                Err(e) => {
                    for (name, sha) in pending {
                        let _ = self.commit_one(name, sha, false).await;
                    }
                    let _ = self.complete_batch(batch_id, EResult::Fail).await;
                    return Err(e);
                }
            }
        }
        for (name, sha) in pending {
            if let Err(e) = self.commit_one(name, sha, true).await {
                let _ = self.complete_batch(batch_id, EResult::Fail).await;
                return Err(e);
            }
        }
        self.complete_batch(batch_id, EResult::OK).await
    }
}

/// Answers code-type Guard confirmations by asking `GuardPrompt` on a blocking
/// thread. Composed with `DeviceConfirmationHandler`; steam-vent also polls the
/// auth session while this waits, so approving in the mobile app still works.
struct PromptHandler {
    guard: Arc<dyn GuardPrompt>,
}

impl AuthConfirmationHandler for PromptHandler {
    async fn handle_confirmation(self, allowed: &[ConfirmationMethod]) -> Option<ConfirmationAction> {
        let method = allowed.iter().find(|m| m.token_type().is_some())?.clone();
        let kind = match method.token_type()? {
            GuardTokenType::Email => GuardKind::Email,
            GuardTokenType::Device => GuardKind::Authenticator,
        };
        let guard = self.guard.clone();
        let code = tokio::task::spawn_blocking(move || guard.ask_code(kind))
            .await
            .ok()
            .flatten()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty());
        let Some(code) = code else {
            return Some(ConfirmationAction::Abort);
        };
        // steam-vent's SteamGuardToken has no public constructor; feed the code
        // through its line-reading handler instead.
        UserProvidedAuthConfirmationHandler::new(
            std::io::Cursor::new(format!("{code}\n").into_bytes()),
            tokio::io::sink(),
        )
        .handle_confirmation(std::slice::from_ref(&method))
        .await
    }
}

/// Keeps Guard machine tokens in memory only: after the first login the refresh
/// token is all we need, and Android has no user cache dir.
#[derive(Default)]
struct MemoryGuardStore(std::collections::HashMap<String, String>);

impl GuardDataStore for MemoryGuardStore {
    type Err = Infallible;

    async fn store(&mut self, account: &str, machine_token: String) -> Result<(), Self::Err> {
        if !machine_token.is_empty() {
            self.0.insert(account.to_string(), machine_token);
        }
        Ok(())
    }

    async fn load(&mut self, account: &str) -> Result<Option<String>, Self::Err> {
        Ok(self.0.get(account).cloned())
    }
}

/// A `DuplicateRequest` on begin-upload is only a no-op if the cloud already
/// lists `name` with this SHA-1.
pub(crate) fn duplicate_confirmed(listing: &[CloudFile], name: &str, sha1_hex: &str) -> bool {
    listing.iter().any(|f| f.name == name && f.sha1_hex.eq_ignore_ascii_case(sha1_hex))
}

async fn discover() -> Result<ServerList, CloudError> {
    let client = http_client(CONNECT_TIMEOUT, READ_TIMEOUT)?;
    ServerList::discover_with(DiscoverOptions::default().with_web_client(client))
        .await
        .map_err(|e| CloudError::Network { msg: format!("Steam server discovery: {e}") })
}

/// steam-vent 0.5's `EResult` has no `InvalidSignature`; `Revoked` covers a
/// token revoked from the Steam account page.
fn is_auth_eresult(r: EResult) -> bool {
    matches!(r, EResult::AccessDenied | EResult::InvalidPassword | EResult::Expired | EResult::Revoked)
}

/// Token logon: a malformed, expired or revoked token means "sign in again".
pub(crate) fn map_token_login_error(e: ConnectionError) -> CloudError {
    match e {
        ConnectionError::AccessToken(_) => CloudError::AuthExpired,
        ConnectionError::LoginError(LoginError::InvalidCredentials) => CloudError::AuthExpired,
        ConnectionError::LoginError(LoginError::Unknown(r)) if is_auth_eresult(r) => CloudError::AuthExpired,
        ConnectionError::Network(NetworkError::ApiError(r)) if is_auth_eresult(r) => CloudError::AuthExpired,
        other => map_common(other),
    }
}

fn map_password_login_error(e: ConnectionError) -> CloudError {
    match e {
        ConnectionError::LoginError(LoginError::InvalidCredentials)
        | ConnectionError::Network(NetworkError::ApiError(EResult::InvalidPassword)) => CloudError::InvalidCredentials,
        other => map_common(other),
    }
}

fn map_common(e: ConnectionError) -> CloudError {
    match e {
        ConnectionError::Aborted
        | ConnectionError::UnsupportedConfirmationAction(_)
        | ConnectionError::LoginError(LoginError::SteamGuardRequired) => CloudError::GuardRequired,
        ConnectionError::Network(n) => net_err("login", n),
        other => CloudError::Protocol { msg: format!("login: {other}") },
    }
}

fn net_err(what: &str, e: NetworkError) -> CloudError {
    match e {
        NetworkError::ApiError(r) => CloudError::Protocol { msg: format!("{what}: Steam returned {r:?}") },
        NetworkError::MalformedBody(_) | NetworkError::DifferentServiceMethod(..) => {
            CloudError::Protocol { msg: format!("{what}: {e}") }
        }
        other => CloudError::Network { msg: format!("{what}: {other}") },
    }
}

/// HTTP client for block transfers. A stalled connect or read fails (as
/// `CloudError::Network`, via `http_err`) instead of hanging the sync.
fn http_client(connect: Duration, read: Duration) -> Result<reqwest::Client, CloudError> {
    reqwest::Client::builder()
        .use_preconfigured_tls(tls_config())
        .connect_timeout(connect)
        .read_timeout(read)
        .build()
        .map_err(|e| CloudError::Protocol { msg: format!("HTTP client setup: {e}") })
}

/// TLS for every HTTPS request, verified against the bundled Mozilla roots
/// (`webpki-roots`, as steam-vent's websocket transport does). reqwest's default
/// rustls verifier is `rustls-platform-verifier`, which on Android needs JNI
/// initialisation plus a Kotlin component and otherwise fails every request
/// with "Expect rustls-platform-verifier to be initialized".
fn tls_config() -> rustls::ClientConfig {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("aws-lc-rs supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

fn http_err(e: reqwest::Error) -> CloudError {
    CloudError::Network { msg: format!("HTTP: {e}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_logon_auth_failures_map_to_auth_expired() {
        for r in [EResult::AccessDenied, EResult::InvalidPassword, EResult::Expired, EResult::Revoked] {
            assert_eq!(
                map_token_login_error(ConnectionError::LoginError(LoginError::Unknown(r))),
                CloudError::AuthExpired
            );
            assert_eq!(
                map_token_login_error(ConnectionError::Network(NetworkError::ApiError(r))),
                CloudError::AuthExpired
            );
        }
        assert_eq!(
            map_token_login_error(ConnectionError::LoginError(LoginError::InvalidCredentials)),
            CloudError::AuthExpired
        );
    }

    #[test]
    fn token_logon_network_failure_is_not_auth_expired() {
        let e = map_token_login_error(ConnectionError::Network(NetworkError::Timeout));
        assert!(matches!(e, CloudError::Network { .. }), "{e:?}");
    }

    #[test]
    fn duplicate_request_needs_matching_name_and_sha() {
        let f = |name: &str, sha: &str| CloudFile { name: name.into(), sha1_hex: sha.into(), size: 3, timestamp: 0 };
        let sha = "a9993e364706816aba3e25717850c26c9cd0d89d";
        let listing = vec![f("a", sha), f("b", "0000000000000000000000000000000000000000")];
        assert!(duplicate_confirmed(&listing, "a", sha));
        assert!(duplicate_confirmed(&listing, "a", &sha.to_uppercase()));
        assert!(!duplicate_confirmed(&listing, "b", sha), "same name, other content");
        assert!(!duplicate_confirmed(&listing, "c", sha), "name not in cloud");
        assert!(!duplicate_confirmed(&[], "a", sha));
    }

    #[test]
    fn token_logon_revoked_is_auth_expired() {
        assert_eq!(
            map_token_login_error(ConnectionError::LoginError(LoginError::Unknown(EResult::Revoked))),
            CloudError::AuthExpired
        );
        assert_eq!(
            map_token_login_error(ConnectionError::Network(NetworkError::ApiError(EResult::Revoked))),
            CloudError::AuthExpired
        );
    }

    #[test]
    fn wrong_password_is_invalid_credentials() {
        assert_eq!(
            map_password_login_error(ConnectionError::LoginError(LoginError::InvalidCredentials)),
            CloudError::InvalidCredentials
        );
    }

    /// Seen live on Android 2026-12-17: Steam answers a wrong username/password
    /// with an `InvalidPassword` API error, not `LoginError::InvalidCredentials`.
    #[test]
    fn wrong_password_api_error_is_invalid_credentials() {
        assert_eq!(
            map_password_login_error(ConnectionError::Network(NetworkError::ApiError(EResult::InvalidPassword))),
            CloudError::InvalidCredentials
        );
    }

    /// A server that accepts but never answers must fail as `Network`, not hang.
    #[tokio::test]
    async fn http_read_timeout_is_network_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _hold = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let client = http_client(Duration::from_secs(1), Duration::from_millis(200)).unwrap();
        let started = std::time::Instant::now();
        let e = client.get(format!("http://{addr}/")).send().await.map_err(http_err).unwrap_err();
        assert!(matches!(e, CloudError::Network { .. }), "{e:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn default_http_client_builds() {
        http_client(CONNECT_TIMEOUT, READ_TIMEOUT).unwrap();
    }

    #[test]
    fn cancelled_guard_is_guard_required() {
        assert_eq!(map_password_login_error(ConnectionError::Aborted), CloudError::GuardRequired);
    }
}
