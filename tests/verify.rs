//! Verification against a real TUF registry served over loopback HTTP.
//!
//! The fixture is a copy of the development registry's public metadata and
//! targets (no private keys). Negative cases replay older *validly signed*
//! metadata or tamper with the target bytes.

use forgemesh::verify::verify;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

const ANCHOR: &str = "875260ec08b298406d9bbca19de8eebdd7e5f4947400a9ec6e78b32976b9f1b3";

struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn serve(root: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => handle(stream, &root),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            stop,
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut stream) = TcpStream::connect(self.addr) {
            let _ =
                stream.write_all(b"GET /__stop HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn handle(stream: TcpStream, root: &Path) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
            break;
        }
    }
    let path = line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");
    let file = root.join(path.trim_start_matches('/'));
    let mut stream = stream;
    let body = file.is_file().then(|| fs::read(&file).ok()).flatten();
    match body {
        Some(body) if file.starts_with(root) => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
        _ => {
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
    }
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(Path::new("tests/fixtures/verify"), dir.path());
    dir
}

fn copy_tree(src: &Path, dst: &Path) {
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&target).unwrap();
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn cache() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn failure(result: anyhow::Result<Value>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[test]
fn verifies_the_test_registry_manifest_and_persists_state() {
    let site = fixture();
    let server = Server::serve(site.path().to_path_buf());
    let cache = cache();
    let manifest = verify(&server.url(), ANCHOR, "rehearsal", cache.path()).unwrap();
    assert_eq!(manifest["codename"], "REHEARSAL");
    assert_eq!(manifest["protocol"], 1);
    assert_eq!(manifest["swarm"], "rehearsal");

    let store = cache.path().join(&ANCHOR[..16]);
    for file in [
        "root.json",
        "timestamp.json",
        "snapshot.json",
        "versions.json",
    ] {
        assert!(store.join(file).exists(), "{file} must be persisted");
    }
}

#[test]
fn wrong_anchor_fails_before_trusting_metadata() {
    let site = fixture();
    let server = Server::serve(site.path().to_path_buf());
    let error = failure(verify(
        &server.url(),
        &"0".repeat(64),
        "rehearsal",
        cache().path(),
    ));
    assert!(error.contains("trust anchor mismatch"), "{error}");
}

#[test]
fn tampered_target_is_rejected() {
    let site = fixture();
    let file = site
        .path()
        .join("targets/swarms/rehearsal/33532e8667ac041c52bba76eaec8f544453f9aa83e015fb9702d4d1a100d2cdf.manifest.json");
    let data = fs::read(&file).unwrap();
    fs::write(
        &file,
        String::from_utf8_lossy(&data).replace("REHEARSAL", "REHEARSAX"),
    )
    .unwrap();
    let server = Server::serve(site.path().to_path_buf());
    let error = failure(verify(&server.url(), ANCHOR, "rehearsal", cache().path()));
    assert!(error.contains("SHA-256"), "{error}");
}

#[test]
fn unknown_swarm_is_not_signed() {
    let site = fixture();
    let server = Server::serve(site.path().to_path_buf());
    let error = failure(verify(&server.url(), ANCHOR, "vie", cache().path()));
    assert!(error.contains("not signed"), "{error}");
}

#[test]
fn replayed_older_delegated_role_is_rejected() {
    let site = fixture();
    let metadata = site.path().join("metadata");
    fs::copy(
        metadata.join("1.rehearsal.json"),
        metadata.join("2.rehearsal.json"),
    )
    .unwrap();
    let server = Server::serve(site.path().to_path_buf());
    let error = failure(verify(&server.url(), ANCHOR, "rehearsal", cache().path()));
    assert!(error.contains("version mismatch"), "{error}");
}

#[test]
fn replayed_older_targets_role_is_rejected() {
    let site = fixture();
    let metadata = site.path().join("metadata");
    fs::copy(
        metadata.join("1.targets.json"),
        metadata.join("2.targets.json"),
    )
    .unwrap();
    let server = Server::serve(site.path().to_path_buf());
    let error = failure(verify(&server.url(), ANCHOR, "rehearsal", cache().path()));
    assert!(error.contains("version mismatch"), "{error}");
}

#[test]
fn persisted_version_floor_blocks_a_registry_rollback() {
    let site = fixture();
    let server = Server::serve(site.path().to_path_buf());
    let cache = cache();
    verify(&server.url(), ANCHOR, "rehearsal", cache.path()).unwrap();

    let state = cache.path().join(&ANCHOR[..16]).join("versions.json");
    let mut versions: Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
    versions["timestamp"] = json!(u64::MAX);
    fs::write(&state, serde_json::to_vec(&versions).unwrap()).unwrap();

    let error = failure(verify(&server.url(), ANCHOR, "rehearsal", cache.path()));
    assert!(error.contains("rollback"), "{error}");
}

#[test]
fn missing_root_returns_download_failure() {
    let empty = tempfile::tempdir().unwrap();
    let server = Server::serve(empty.path().to_path_buf());
    let error = failure(verify(&server.url(), ANCHOR, "rehearsal", cache().path()));
    assert!(error.contains("downloading 1.root.json"), "{error}");
}

#[test]
fn expired_timestamp_is_rejected() {
    let site = fixture();
    fs::copy(
        site.path().join("expired_timestamp.json"),
        site.path().join("metadata/timestamp.json"),
    )
    .unwrap();
    let server = Server::serve(site.path().to_path_buf());
    let error = failure(verify(&server.url(), ANCHOR, "rehearsal", cache().path()));
    assert!(error.contains("expired"), "{error}");
}
