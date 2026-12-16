//! Live Steam Cloud tests against the user's real account. Run once, serially:
//!     cargo test -p sdv_sync_core --features fake --test cloud_live -- --ignored --test-threads=1
//! Credentials: env STEAM_USER / STEAM_REFRESH_TOKEN, else repo-root `.steam-token`
//! (line 1 user, line 2 refresh token). Without either, each test prints a skip
//! message and returns. The token is never printed.

use sdv_sync_core::cloud::steam::SteamCloud;
use sdv_sync_core::cloud::{CloudBackend, CloudError};
use sdv_sync_core::model::FileBlob;
use sdv_sync_core::paths::CLOUD_SAVE_PREFIX;

/// The only farm a test may ever write to or delete from.
const TEST_FARM: &str = "SdvSyncTest_1/";

fn creds() -> Option<(String, String)> {
    if let (Ok(u), Ok(t)) = (std::env::var("STEAM_USER"), std::env::var("STEAM_REFRESH_TOKEN")) {
        if !u.is_empty() && !t.is_empty() {
            return Some((u, t));
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.steam-token");
    let saved = std::fs::read_to_string(path).ok()?;
    let mut lines = saved.lines();
    let user = lines.next()?.trim().to_string();
    let token = lines.next()?.trim().to_string();
    (!user.is_empty() && !token.is_empty()).then_some((user, token))
}

async fn login() -> Option<std::sync::Arc<SteamCloud>> {
    let Some((user, token)) = creds() else {
        println!("SKIP: no STEAM_USER/STEAM_REFRESH_TOKEN and no .steam-token");
        return None;
    };
    Some(SteamCloud::login_token(user, token).await.expect("token login"))
}

fn assert_test_farm(name: &str) {
    let allowed = format!("{CLOUD_SAVE_PREFIX}{TEST_FARM}");
    assert!(name.starts_with(&allowed), "refusing to touch non-test file {name}");
}

#[tokio::test]
#[ignore]
async fn live_list_contains_save_game_info() {
    let Some(cloud) = login().await else { return };
    let files = cloud.list().await.unwrap();
    println!("listed {} cloud files", files.len());
    let sgi = files
        .iter()
        .find(|f| f.name.starts_with(CLOUD_SAVE_PREFIX) && f.name.ends_with("/SaveGameInfo"))
        .expect("a SaveGameInfo in Steam Cloud");
    assert_eq!(sgi.sha1_hex.len(), 40);
    assert!(sgi.size > 0 && sgi.timestamp > 0);
    let bytes = cloud.download(&sgi.name).await.unwrap();
    assert_eq!(bytes.len() as u64, sgi.size);
    assert!(bytes.starts_with(b"<?xml") || bytes.starts_with(b"\xEF\xBB\xBF<?xml"));
}

#[tokio::test]
#[ignore]
async fn live_bad_token_is_auth_expired() {
    if creds().is_none() {
        println!("SKIP: no STEAM_USER/STEAM_REFRESH_TOKEN and no .steam-token");
        return;
    }
    let (user, _) = creds().unwrap();
    let res = SteamCloud::login_token(user, "x".into()).await;
    assert!(matches!(res, Err(CloudError::AuthExpired)), "{:?}", res.err());
}

#[tokio::test]
#[ignore]
async fn live_upload_roundtrip_test_farm() {
    let Some(cloud) = login().await else { return };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    // One 2-file batch, both inside the throwaway farm (like a real farm upload).
    let contents: [(&str, &[u8]); 2] = [
        ("SaveGameInfo", b"<?xml sdvsync test"),
        ("SdvSyncTest_1", b"<?xml sdvsync test farm file"),
    ];
    let batch: Vec<(String, FileBlob)> = contents
        .iter()
        .map(|(file, bytes)| {
            let name = format!("{CLOUD_SAVE_PREFIX}{TEST_FARM}{file}");
            assert_test_farm(&name);
            let blob = FileBlob {
                rel_path: format!("{TEST_FARM}{file}"),
                bytes: bytes.to_vec(),
                mtime_unix: now,
            };
            (name, blob)
        })
        .collect();
    let names: Vec<String> = batch.iter().map(|(n, _)| n.clone()).collect();

    let before = cloud.list().await.unwrap();
    assert!(
        !before.iter().any(|f| f.name.contains("SdvSyncTest")),
        "test farm already in cloud before the test"
    );

    for name in &names {
        assert_test_farm(name);
    }
    let upload = cloud.upload_batch(batch).await;
    // Verify, but always clean up before asserting.
    let listed = cloud.list().await;
    let mut downloaded = Vec::new();
    for name in &names {
        downloaded.push(cloud.download(name).await);
    }
    let mut deleted = Vec::new();
    for name in &names {
        assert_test_farm(name);
        deleted.push(cloud.delete_file(name).await);
    }
    let after = cloud.list().await.unwrap();

    upload.unwrap();
    let listed = listed.unwrap();
    for (i, (_, bytes)) in contents.iter().enumerate() {
        let name = &names[i];
        let entry = listed.iter().find(|f| &f.name == name).expect("uploaded file listed");
        assert_eq!(entry.sha1_hex, sha1_hex(bytes), "{name}");
        assert_eq!(entry.size, bytes.len() as u64, "{name}");
        assert_eq!(downloaded[i].as_ref().unwrap(), bytes, "{name}");
    }
    for d in deleted {
        d.unwrap();
    }
    assert!(!after.iter().any(|f| f.name.contains("SdvSyncTest")), "test files still in cloud");
    assert_eq!(after.len(), before.len(), "cloud file count changed");
    println!(
        "2-file batch roundtrip ok; both test files deleted ({} files before and after)",
        after.len()
    );
}

fn sha1_hex(b: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    Sha1::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}
