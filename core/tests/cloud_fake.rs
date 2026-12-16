use std::io::Write;

use sdv_sync_core::cloud::fake::FakeCloud;
use sdv_sync_core::cloud::{CloudBackend, decode_download};
use sdv_sync_core::model::FileBlob;
use sdv_sync_core::paths::CLOUD_SAVE_PREFIX;

fn blob(rel: &str, bytes: &[u8]) -> FileBlob {
    FileBlob { rel_path: rel.into(), bytes: bytes.to_vec(), mtime_unix: 1_700_000_000 }
}

#[test]
fn decode_download_passthrough_when_sizes_equal() {
    let body = b"<?xml plain".to_vec();
    assert_eq!(decode_download(body.clone(), 11, 11).unwrap(), body);
}

#[test]
fn decode_download_inflates_zip() {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("SaveGameInfo", opts).unwrap();
        zw.write_all(b"<?xml x").unwrap();
        zw.finish().unwrap();
    }
    let body = buf.into_inner();
    let len = body.len() as u32;
    assert_eq!(decode_download(body, len, 7).unwrap(), b"<?xml x".to_vec());
}

#[test]
fn decode_download_garbage_is_protocol_error() {
    let err = decode_download(b"not a zip".to_vec(), 9, 100).unwrap_err();
    assert!(matches!(err, sdv_sync_core::cloud::CloudError::Protocol { .. }), "{err:?}");
}

#[tokio::test]
async fn upload_then_list_reports_sha1() {
    let cloud = FakeCloud::new();
    let name = format!("{CLOUD_SAVE_PREFIX}A_1/SaveGameInfo");
    cloud.upload_batch(vec![(name.clone(), blob("A_1/SaveGameInfo", b"abc"))]).await.unwrap();
    let files = cloud.list().await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, name);
    assert_eq!(files[0].sha1_hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(files[0].size, 3);
    assert_eq!(cloud.download(&name).await.unwrap(), b"abc".to_vec());
}

#[tokio::test]
async fn failed_upload_batch_commits_nothing() {
    let mut cloud = FakeCloud::new();
    let a = format!("{CLOUD_SAVE_PREFIX}A_1/A_1");
    cloud.insert(&a, b"old".to_vec());
    let before = cloud.list().await.unwrap();
    cloud.fail_upload = true;
    let res = cloud
        .upload_batch(vec![
            (a.clone(), blob("A_1/A_1", b"new")),
            (format!("{CLOUD_SAVE_PREFIX}A_1/SaveGameInfo"), blob("A_1/SaveGameInfo", b"x")),
        ])
        .await;
    assert!(res.is_err());
    assert_eq!(cloud.list().await.unwrap(), before);
}

#[tokio::test]
async fn fail_download_of_switch_errors_only_that_file() {
    let mut cloud = FakeCloud::new();
    cloud.insert("a", b"1".to_vec());
    cloud.insert("b", b"2".to_vec());
    cloud.fail_download_of = Some("a".into());
    assert!(cloud.download("a").await.is_err());
    assert_eq!(cloud.download("b").await.unwrap(), b"2".to_vec());
}
