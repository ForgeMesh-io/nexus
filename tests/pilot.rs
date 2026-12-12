use base64::{Engine as _, engine::general_purpose::STANDARD};
use forgemesh::{
    pilot::{Pilot, PilotError},
    pilot_cli::{execute_action, publish_local},
    pilot_github::{GitHubPublisher, GitHubReader, Transport},
    pilot_http::HttpServer,
    pilot_mcp::{McpHttpBridge, handle_jsonrpc},
    pilot_patch::check_patch,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

const BASE: &str = "1111111111111111111111111111111111111111";
const HEAD2: &str = "2222222222222222222222222222222222222222";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn raw_http(port: u16, req: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    stream.read_to_string(&mut buf).unwrap();
    let (head, body) = buf.split_once("\r\n\r\n").unwrap();
    let status: u16 = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (status, body.to_owned())
}

#[test]
fn pilot_ledger_enforces_fencing_independence_idempotency_and_clock_guard() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("pilot.db");
    let now = AtomicI64::new(1_000);
    let ledger = Pilot::with_clock(&db, {
        let ptr = &now as *const AtomicI64 as usize;
        Box::new(move || unsafe { &*(ptr as *const AtomicI64) }.load(Ordering::Relaxed))
    });

    ledger.initialize("ForgeMesh-io/nexus", 1, 600, 1).unwrap();
    let contrib = ledger.enroll("dev1", "alice", "contributor").unwrap();
    let alias_rev = ledger.enroll("rev-alias", "alice", "reviewer").unwrap();
    let rev = ledger.enroll("rev1", "bob", "reviewer").unwrap();
    let maint = ledger.enroll("maint1", "carol", "maintainer").unwrap();
    let pub_tok = ledger.enroll("pub1", "dave", "publisher").unwrap();

    ledger
        .add_task(
            "issue-1",
            1,
            BASE,
            "Check build doc",
            &["docs/".to_owned()],
            "report",
        )
        .unwrap();
    ledger
        .add_task(
            "issue-2",
            2,
            BASE,
            "Second task",
            &["docs/".to_owned()],
            "report",
        )
        .unwrap();

    // Idempotent claim with request_id + conflict on different payload for same request_id.
    let lease = ledger.claim(&contrib, "issue-1", Some("req-1")).unwrap();
    assert_eq!(lease, 1);
    assert_eq!(ledger.claim(&contrib, "issue-1", Some("req-1")).unwrap(), 1);
    assert_eq!(
        ledger
            .claim(&contrib, "issue-2", Some("req-1"))
            .unwrap_err()
            .code,
        "conflict"
    );

    // Active limit 1 blocks claiming issue-2 while issue-1 is leased.
    assert_eq!(
        ledger.claim(&contrib, "issue-2", None).unwrap_err().code,
        "capacity"
    );

    // Submit report.
    let digest = ledger
        .submit(
            &contrib,
            "issue-1",
            lease,
            "Checked docs/build.md at commit.",
            Some("req-sub"),
        )
        .unwrap();
    assert_eq!(
        ledger
            .submit(
                &contrib,
                "issue-1",
                lease,
                "Checked docs/build.md at commit.",
                Some("req-sub")
            )
            .unwrap(),
        digest
    );

    // Waiting-review slot holds capacity.
    assert_eq!(
        ledger.claim(&contrib, "issue-2", None).unwrap_err().code,
        "capacity"
    );

    // Same-owner reviewer is rejected.
    assert_eq!(
        ledger
            .review(&alias_rev, "issue-1", &digest, "pass", "verified", None)
            .unwrap_err()
            .code,
        "independence"
    );

    // Independent reviewer validates exact digest.
    assert_eq!(
        ledger
            .review(&rev, "issue-1", &digest, "pass", "matched verbatim", None)
            .unwrap(),
        "validated"
    );
    let queue = ledger.operator_queue().unwrap();
    assert_eq!(queue["tasks"][0]["state"], "needs_maintainer");

    // Maintainer authorizes, local sink delivers and records receipt.
    let marker = ledger.authorize(&maint, "issue-1", &digest).unwrap();
    assert_eq!(marker.len(), 32);
    let sink = dir.path().join("sink");
    fs::create_dir(&sink).unwrap();
    assert_eq!(
        publish_local(&ledger, &pub_tok, "issue-1", BASE, sink.to_str().unwrap()).unwrap(),
        1
    );
    assert!(sink.join(format!("{marker}.json")).is_file());

    // Clock regression halts new claims until time catches up and maintainer resolves.
    now.store(900, Ordering::Relaxed);
    assert_eq!(
        ledger.claim(&contrib, "issue-2", None).unwrap_err().code,
        "clock_regression"
    );
    assert_eq!(
        ledger.discover(&contrib).unwrap_err().code,
        "clock_regression"
    );
    now.store(1_050, Ordering::Relaxed);
    ledger.resolve_clock(&maint).unwrap();
    assert_eq!(ledger.claim(&contrib, "issue-2", None).unwrap(), 1);
    let disc = ledger.discover(&contrib).unwrap();
    assert_eq!(disc["held"][0]["id"], "issue-2");
    ledger.release(&contrib, "issue-2").unwrap();
    assert!(
        ledger.discover(&contrib).unwrap()["held"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let bk = ledger
        .backup_and_check(&dir.path().join("snapshot.db"))
        .unwrap();
    assert_eq!(bk["integrity"], "ok");
    assert_eq!(bk["foreign_key_issues"], 0);

    // Emergency stop blocks further intake, while audit remains readable.
    ledger.stop(&maint).unwrap();
    assert_eq!(ledger.discover(&contrib).unwrap_err().code, "stopped");
    assert!(!ledger.audit().unwrap().is_empty());
}

fn bwrap_available() -> bool {
    std::process::Command::new("bwrap")
        .args([
            "--unshare-all",
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind-try",
            "/lib",
            "/lib",
            "--ro-bind-try",
            "/lib64",
            "/lib64",
            "/usr/bin/true",
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn pilot_patch_checks_scope_and_isolation_in_bubblewrap() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("docs/guide.md"), "line one\n").unwrap();
    fs::write(repo.join("README.md"), "root\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@example.org",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "init",
        ],
    );
    let sha = git(&repo, &["rev-parse", "HEAD"]);

    let mode_patch =
        "diff --git a/docs/guide.md b/docs/guide.md\nold mode 100644\nnew mode 100755\n";
    let bad = check_patch(&repo, &sha, &["docs/".to_owned()], mode_patch).unwrap();
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["reason"], "forbidden_change");

    let good_patch = "diff --git a/docs/guide.md b/docs/guide.md\n--- a/docs/guide.md\n+++ b/docs/guide.md\n@@ -1 +1 @@\n-line one\n+line two\n";
    if !bwrap_available() && std::env::var_os("NEXUS_TEST_BWRAP").is_none() {
        let err = check_patch(&repo, &sha, &["docs/".to_owned()], good_patch).unwrap_err();
        assert!(matches!(
            err.code,
            "sandbox_unavailable" | "base_unavailable"
        ));
        return;
    }

    let res = check_patch(&repo, &sha, &["docs/".to_owned()], good_patch).unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["files"], json!(["docs/guide.md"]));

    let oos_patch = "diff --git a/README.md b/README.md\n--- a/README.md\n+++ b/README.md\n@@ -1 +1 @@\n-root\n+changed\n";
    let oos = check_patch(&repo, &sha, &["docs/".to_owned()], oos_patch).unwrap();
    assert_eq!(oos["ok"], false);
    assert_eq!(oos["reason"], "out_of_scope");
}

struct MockTransport {
    routes: Mutex<HashMap<String, Value>>,
    posted: Mutex<Vec<(String, String)>>,
}

impl Transport for MockTransport {
    fn request(
        &self,
        path: &str,
        body: Option<&str>,
        missing_ok: bool,
    ) -> Result<Option<Value>, PilotError> {
        if let Some(body) = body {
            self.posted
                .lock()
                .unwrap()
                .push((path.to_owned(), body.to_owned()));
            let id = self.posted.lock().unwrap().len() as i64 + 100;
            return Ok(Some(json!({
                "id": id,
                "body": body,
                "user": {"id": 42}
            })));
        }
        match self.routes.lock().unwrap().get(path).cloned() {
            Some(v) => Ok(Some(v)),
            None if missing_ok => Ok(None),
            None => Err(PilotError::new("github_unavailable")),
        }
    }
}

#[test]
fn pilot_github_proposes_and_publishes_with_consent_check() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("pilot.db");
    let ledger = Pilot::new(&db);
    ledger.initialize("ForgeMesh-io/nexus", 2, 600, 1).unwrap();
    let contrib = ledger.enroll("dev1", "alice", "contributor").unwrap();
    let rev = ledger.enroll("rev1", "bob", "reviewer").unwrap();
    let maint = ledger.enroll("maint1", "carol", "maintainer").unwrap();
    let pub_tok = ledger.enroll("pub1", "dave", "publisher").unwrap();

    let consent_b64 =
        STANDARD.encode(json!({"nexus": 1, "issues": [5], "read": ["docs/"]}).to_string());
    let mut routes = HashMap::new();
    routes.insert(
        "/repos/forgemesh-io/nexus".to_owned(),
        json!({"private": false, "full_name": "ForgeMesh-io/nexus", "default_branch": "main"}),
    );
    routes.insert(
        "/repos/forgemesh-io/nexus/commits/main".to_owned(),
        json!({"sha": BASE}),
    );
    routes.insert(
        format!("/repos/forgemesh-io/nexus/contents/.github/nexus.json?ref={BASE}"),
        json!({"type": "file", "encoding": "base64", "content": consent_b64}),
    );
    routes.insert(
        "/repos/forgemesh-io/nexus/issues/5".to_owned(),
        json!({"number": 5, "state": "open", "locked": false, "title": "Check docs", "labels": [], "comments": 0}),
    );
    routes.insert(
        "/repos/forgemesh-io/nexus/issues/5/timeline?per_page=100&page=1".to_owned(),
        json!([]),
    );
    let transport = MockTransport {
        routes: Mutex::new(routes),
        posted: Mutex::new(vec![]),
    };
    let proposal = GitHubReader::new(&transport).propose(&ledger).unwrap();
    assert_eq!(proposal["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(proposal["candidates"][0]["issue"], 5);

    ledger
        .add_task(
            "issue-5",
            5,
            BASE,
            "Check docs",
            &["docs/".to_owned()],
            "report",
        )
        .unwrap();
    let lease = ledger.claim(&contrib, "issue-5", None).unwrap();
    let digest = ledger
        .submit(&contrib, "issue-5", lease, "All good", None)
        .unwrap();
    ledger
        .review(&rev, "issue-5", &digest, "pass", "ok", None)
        .unwrap();
    ledger.authorize(&maint, "issue-5", &digest).unwrap();

    // Advance HEAD on an unrelated file -> compare allows unchanged read scope.
    {
        let mut r = transport.routes.lock().unwrap();
        r.insert(
            "/repos/forgemesh-io/nexus/commits/main".to_owned(),
            json!({"sha": HEAD2}),
        );
        r.insert(
            format!("/repos/forgemesh-io/nexus/contents/.github/nexus.json?ref={HEAD2}"),
            json!({"type": "file", "encoding": "base64", "content": consent_b64}),
        );
        r.insert(
            format!("/repos/forgemesh-io/nexus/compare/{BASE}...{HEAD2}"),
            json!({"status": "ahead", "total_commits": 1, "files": [{"filename": "README.md"}]}),
        );
    }
    let publisher = GitHubPublisher::new(&transport, 42).unwrap();
    let receipt = publisher.publish(&ledger, &pub_tok, "issue-5").unwrap();
    assert_eq!(receipt, 101);
    assert_eq!(transport.posted.lock().unwrap().len(), 1);
}

#[test]
fn pilot_http_and_mcp_enforce_loopback_boundaries_and_forward_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("pilot.db");
    execute_action(
        &Pilot::new(&db),
        "initialize",
        br#"{"repository":"ForgeMesh-io/nexus","active_limit":2,"lease_seconds":600,"publication_limit":1}"#,
    )
    .unwrap();
    let ledger = Pilot::new(&db);
    let contrib = ledger.enroll("dev1", "alice", "contributor").unwrap();
    ledger
        .add_task("issue-1", 1, BASE, "Check", &["docs/".to_owned()], "report")
        .unwrap();

    let server = HttpServer::bind(&db, 0).unwrap();
    let api_port = server.addr().port();
    let stop_api = server.stop_handle();
    let api_thread = std::thread::spawn(move || {
        let _ = server.serve();
    });

    let mcp = McpHttpBridge::bind(api_port, 0).unwrap();
    let mcp_port = mcp.addr().port();
    let stop_mcp = mcp.stop_handle();
    let mcp_thread = std::thread::spawn(move || {
        let _ = mcp.serve();
    });

    // Wrong Host or Origin on participant HTTP API -> 403.
    let (status, _) = raw_http(
        api_port,
        &format!(
            "POST /v1/discover HTTP/1.1\r\nHost: 127.0.0.1:{api_port}\r\nOrigin: https://evil.test\r\nAuthorization: Bearer {contrib}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        ),
    );
    assert_eq!(status, 403);

    // Duplicate JSON keys -> 400.
    let dup = r#"{"task":"issue-1","task":"issue-1"}"#;
    let (status, _) = raw_http(
        api_port,
        &format!(
            "POST /v1/claim HTTP/1.1\r\nHost: 127.0.0.1:{api_port}\r\nAuthorization: Bearer {contrib}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{dup}",
            dup.len()
        ),
    );
    assert_eq!(status, 400);

    // MCP Streamable HTTP bridge forwards bearer token and calls discover + claim.
    let mcp_req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"discover","arguments":{}}}).to_string();
    let (status, body) = raw_http(
        mcp_port,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{mcp_port}\r\nAuthorization: Bearer {contrib}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{mcp_req}",
            mcp_req.len()
        ),
    );
    assert_eq!(status, 200);
    let parsed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed["result"]["isError"], false);
    assert_eq!(
        parsed["result"]["structuredContent"]["tasks"][0]["id"],
        "issue-1"
    );

    // Foreign Origin on MCP HTTP bridge -> 403.
    let (status, _) = raw_http(
        mcp_port,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{mcp_port}\r\nOrigin: https://evil.test\r\nAuthorization: Bearer {contrib}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{mcp_req}",
            mcp_req.len()
        ),
    );
    assert_eq!(status, 403);

    // Stdio JSON-RPC handler claims and releases cleanly through participant API.
    let claim_resp = handle_jsonrpc(
        api_port,
        &format!("Bearer {contrib}"),
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"claim","arguments":{"task":"issue-1"}}}),
    )
    .unwrap();
    assert_eq!(claim_resp["result"]["structuredContent"]["lease"], 1);
    let release_resp = handle_jsonrpc(
        api_port,
        &format!("Bearer {contrib}"),
        &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"release","arguments":{"task":"issue-1"}}}),
    )
    .unwrap();
    assert_eq!(
        release_resp["result"]["structuredContent"]["released"],
        "issue-1"
    );

    stop_mcp.store(true, Ordering::Relaxed);
    stop_api.store(true, Ordering::Relaxed);
    mcp_thread.join().unwrap();
    api_thread.join().unwrap();
}

#[test]
fn backup_writes_0600_preserves_prior_on_corrupt_and_restore_requires_stopped_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("pilot.db");
    let backup = tmp.path().join("pilot.bak");

    let pilot = Pilot::new(&db);
    pilot.initialize("acme/demo", 1, 600, 1).unwrap();
    let maint = pilot.enroll("maint1", "carol", "maintainer").unwrap();
    pilot
        .add_task(
            "issue-1",
            1,
            BASE,
            "Backup target",
            &["docs/".to_owned()],
            "report",
        )
        .unwrap();

    pilot.backup_and_check(&backup).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let db_mode = fs::metadata(&db).unwrap().permissions().mode() & 0o777;
        let bak_mode = fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
        assert_eq!(db_mode, 0o600);
        assert_eq!(bak_mode, 0o600);
    }

    // Mutate DB after taking backup, and reject restore while not stopped.
    pilot
        .add_task(
            "issue-2",
            2,
            BASE,
            "After backup",
            &["docs/".to_owned()],
            "report",
        )
        .unwrap();
    let while_running = pilot.restore(&maint, &backup);
    assert_eq!(while_running.unwrap_err().code, "conflict");

    // Refuses symlink destination on backup without disturbing good backup.
    #[cfg(unix)]
    {
        let symlink_dst = tmp.path().join("symlink.bak");
        std::os::unix::fs::symlink(&backup, &symlink_dst).unwrap();
        assert!(pilot.backup_and_check(&symlink_dst).is_err());
        assert!(fs::metadata(&backup).unwrap().len() > 0);
    }

    // Stop pilot, restore from backup, verify issue-2 is rolled back and permissions stay 0600.
    pilot.stop(&maint).unwrap();
    pilot.restore(&maint, &backup).unwrap();
    let reopened = Pilot::new(&db);
    let (repo_name, issues) = reopened.task_issues().unwrap();
    assert_eq!(repo_name, "acme/demo");
    assert_eq!(issues, [1].into_iter().collect());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
