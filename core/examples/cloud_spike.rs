//! Feasibility spike: log in to Steam, list Stardew Valley Steam Cloud files,
//! download one SaveGameInfo. Run from the repo root:
//!     cargo run -p sdv_sync_core --example cloud_spike
//! The refresh token is cached in `.steam-token` (gitignored, mode 600) so the
//! second run should log in without a password or Steam Guard prompt.

use std::error::Error;
use std::io::{Read, Write};
use std::path::Path;

use steam_vent::auth::{
    AuthConfirmationHandler, ConsoleAuthConfirmationHandler, DeviceConfirmationHandler,
    FileGuardDataStore,
};
use steam_vent::{Connection, ConnectionTrait, ServerList};
use steam_vent_proto_steam::steammessages_cloud_steamclient::{
    CCloud_ClientFileDownload_Request, CCloud_EnumerateUserFiles_Request,
};

const APP_ID: u32 = 413150;
const TOKEN_FILE: &str = ".steam-token";
const OUT_DIR: &str = "spike-output";

fn prompt(label: &str) -> Result<String, Box<dyn Error>> {
    print!("{label}");
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

fn save_token(user: &str, token: &str) -> Result<(), Box<dyn Error>> {
    std::fs::write(TOKEN_FILE, format!("{user}\n{token}\n"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(TOKEN_FILE, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

async fn connect(servers: &ServerList) -> Result<Connection, Box<dyn Error>> {
    if let Ok(saved) = std::fs::read_to_string(TOKEN_FILE) {
        let mut lines = saved.lines();
        if let (Some(user), Some(token)) = (lines.next(), lines.next()) {
            match Connection::access(servers, user, token).await {
                Ok(c) => {
                    println!("[ok] logged in with saved refresh token (no password, no Guard)");
                    return Ok(c);
                }
                Err(e) => println!("[warn] saved token rejected: {e}; falling back to password"),
            }
        }
    }
    let user = prompt("Steam username: ")?;
    let pass = rpassword::prompt_password("Steam password (hidden): ")?;
    let conn = Connection::login(
        servers,
        &user,
        &pass,
        FileGuardDataStore::user_cache(),
        ConsoleAuthConfirmationHandler::default().or(DeviceConfirmationHandler),
    )
    .await?;
    let token = conn.access_token().ok_or("login returned no token")?.to_string();
    save_token(&user, &token)?;
    println!("[ok] password login; refresh token saved to {TOKEN_FILE} ({} chars)", token.len());
    Ok(conn)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(OUT_DIR)?;
    let servers = ServerList::discover().await?;
    let conn = connect(&servers).await?;

    // 1. Enumerate all cloud files for Stardew Valley, paging.
    let mut files = Vec::new();
    loop {
        let resp = conn
            .service_method(CCloud_EnumerateUserFiles_Request {
                appid: Some(APP_ID),
                extended_details: Some(true),
                count: Some(500),
                start_index: Some(files.len() as u32),
                ..Default::default()
            })
            .await?;
        let total = resp.total_files();
        let n = resp.files.len();
        files.extend(resp.files);
        if n == 0 || files.len() as u32 >= total {
            break;
        }
    }
    let mut listing = String::new();
    for f in &files {
        listing += &format!(
            "{}\tsize={}\tsha={}\tts={}\tplatforms={:?}\n",
            f.filename(),
            f.file_size(),
            f.file_sha(),
            f.timestamp(),
            f.platforms_to_sync
        );
    }
    std::fs::write(Path::new(OUT_DIR).join("cloud_listing.txt"), &listing)?;
    println!("[ok] {} cloud files for app {APP_ID}:\n{listing}", files.len());

    // 2. Download one SaveGameInfo.
    let Some(target) = files.iter().find(|f| f.filename().ends_with("/SaveGameInfo")) else {
        println!("[warn] no SaveGameInfo in Steam Cloud; download test skipped");
        return Ok(());
    };
    let dl = conn
        .service_method(CCloud_ClientFileDownload_Request {
            appid: Some(APP_ID),
            filename: Some(target.filename().to_string()),
            ..Default::default()
        })
        .await?;
    let scheme = if dl.use_https() { "https" } else { "http" };
    let url = format!("{scheme}://{}{}", dl.url_host(), dl.url_path());
    let mut req = reqwest::Client::new().get(&url);
    for h in &dl.request_headers {
        req = req.header(h.name(), h.value());
    }
    let body = req.send().await?.error_for_status()?.bytes().await?.to_vec();
    println!(
        "[ok] downloaded {} bytes (file_size={}, raw_file_size={}, encrypted={})",
        body.len(),
        dl.file_size(),
        dl.raw_file_size(),
        dl.encrypted()
    );
    let content = if dl.raw_file_size() != dl.file_size() {
        println!("[info] sizes differ -> treating body as a zip archive with one entry");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(body))?;
        let mut entry = zip.by_index(0)?;
        let mut out = Vec::new();
        entry.read_to_end(&mut out)?;
        out
    } else {
        body
    };
    std::fs::write(Path::new(OUT_DIR).join("SaveGameInfo.downloaded"), &content)?;
    let head = String::from_utf8_lossy(&content[..content.len().min(60)]);
    println!("[ok] content starts with: {head:?}");
    if content.starts_with(b"<?xml") || content.starts_with(b"\xEF\xBB\xBF<?xml") {
        println!("[PASS] Steam Cloud download works");
    } else {
        println!("[FAIL] content is not XML");
    }
    Ok(())
}
