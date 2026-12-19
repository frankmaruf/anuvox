//! Downloading models (FR-ENG-006) from a server on this computer: checked, going on where a
//! download stopped, and thrown away when it is not the published file.

use anuvox_core::{
    config::Dirs,
    models::{Entry, File, Role, Stopped, download, folder},
};
use sha2::Digest;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

/// Serves `body` at any path; honours `Range: bytes=N-` unless `ranges` is false. Keeps the
/// Range headers it got.
async fn server(body: Vec<u8>, ranges: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (body, kept) = (body.clone(), kept.clone());
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut range = None;
                loop {
                    let mut line = String::new();
                    if stream.read_line(&mut line).await.unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().trim_end_matches('-').parse::<usize>().ok();
                        kept.lock().unwrap().push(line.trim().to_string());
                    }
                }
                let (status, from) = match range {
                    Some(n) if ranges => ("206 Partial Content", n),
                    _ => ("200 OK", 0),
                };
                let part = &body[from..];
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", part.len());
                let s = stream.get_mut();
                s.write_all(head.as_bytes()).await.ok();
                s.write_all(part).await.ok();
                s.shutdown().await.ok();
            });
        }
    });
    (address, seen)
}

fn entry(url: &str, body: &[u8], sha: Option<&str>) -> Entry {
    let sum: String = sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
    Entry {
        id: "test".into(),
        role: Role::Translation,
        title: "Test model".into(),
        about: String::new(),
        license: String::new(),
        args: vec![],
        files: vec![File { path: "llm/test.gguf".into(), url: format!("{url}/test.gguf"), size: body.len() as u64, sha256: sha.map_or(sum, String::from) }],
    }
}

fn dirs() -> (tempfile::TempDir, Dirs) {
    let t = tempfile::tempdir().unwrap();
    let d = Dirs { config: t.path().join("c"), data: t.path().join("d"), cache: t.path().join("k") };
    (t, d)
}

fn body() -> Vec<u8> {
    (0..300_000u32).map(|n| (n * 7 % 251) as u8).collect()
}

#[tokio::test]
async fn a_model_is_downloaded_checked_and_put_in_place() {
    let (_t, d) = dirs();
    let body = body();
    let (url, _) = server(body.clone(), true).await;
    let e = entry(&url, &body, None);
    assert!(!e.present(&d) && e.missing(&d) == body.len() as u64);
    let last = AtomicU64::new(0);
    download(&d, &e, &|done, total| last.store(done * 1000 + u64::from(done == total), Ordering::Relaxed), &AtomicBool::new(false)).await.unwrap();
    assert_eq!(last.load(Ordering::Relaxed), body.len() as u64 * 1000 + 1, "progress reached the end");
    assert!(e.present(&d));
    assert_eq!(std::fs::read(folder(&d).join("llm/test.gguf")).unwrap(), body);
    assert!(!folder(&d).join("llm/test.gguf.part").exists());
}

#[tokio::test]
async fn a_stopped_download_goes_on_where_it_stopped() {
    let (_t, d) = dirs();
    let body = body();
    let (url, seen) = server(body.clone(), true).await;
    let e = entry(&url, &body, None);
    let stop = AtomicBool::new(false);
    let e2 = download(&d, &e, &|done, _| stop.store(done > 50_000, Ordering::Relaxed), &stop).await.unwrap_err();
    assert!(e2.is::<Stopped>(), "{e2:#}");
    let part = folder(&d).join("llm/test.gguf.part");
    let had = std::fs::metadata(&part).unwrap().len();
    assert!(had > 0 && had < body.len() as u64 && !e.present(&d));
    download(&d, &e, &|_, _| {}, &AtomicBool::new(false)).await.unwrap();
    assert_eq!(seen.lock().unwrap().as_slice(), [format!("range: bytes={had}-")]);
    assert_eq!(std::fs::read(folder(&d).join("llm/test.gguf")).unwrap(), body, "the old part and the rest make the whole");
}

#[tokio::test]
async fn a_server_that_ignores_where_it_stopped_sends_it_all_again() {
    let (_t, d) = dirs();
    let body = body();
    let (url, _) = server(body.clone(), false).await;
    let e = entry(&url, &body, None);
    std::fs::create_dir_all(folder(&d).join("llm")).unwrap();
    std::fs::write(folder(&d).join("llm/test.gguf.part"), &body[..1000]).unwrap();
    download(&d, &e, &|_, _| {}, &AtomicBool::new(false)).await.unwrap();
    assert_eq!(std::fs::read(folder(&d).join("llm/test.gguf")).unwrap(), body);
}

#[tokio::test]
async fn a_file_that_is_not_the_published_one_is_thrown_away() {
    let (_t, d) = dirs();
    let body = body();
    let (url, _) = server(body.clone(), true).await;
    let e = entry(&url, &body, Some(&"0".repeat(64)));
    let err = download(&d, &e, &|_, _| {}, &AtomicBool::new(false)).await.unwrap_err();
    assert!(format!("{err:#}").contains("not the file that was published"), "{err:#}");
    assert!(!folder(&d).join("llm/test.gguf").exists() && !folder(&d).join("llm/test.gguf.part").exists());
}

#[tokio::test]
async fn a_model_larger_than_the_free_disk_is_not_begun() {
    let (_t, d) = dirs();
    let mut e = entry("http://127.0.0.1:9", b"x", None);
    e.files[0].size = u64::MAX / 4;
    let err = download(&d, &e, &|_, _| {}, &AtomicBool::new(false)).await.unwrap_err();
    assert!(err.to_string().contains("on the disk, and"), "{err:#}");
}

#[tokio::test]
async fn no_network_says_so_plainly() {
    let (_t, d) = dirs();
    // Nothing listens there.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = entry(&format!("http://127.0.0.1:{port}"), b"x", None);
    let err = download(&d, &e, &|_, _| {}, &AtomicBool::new(false)).await.unwrap_err();
    assert!(format!("{err:#}").contains("cannot reach 127.0.0.1"), "{err:#}");
}
