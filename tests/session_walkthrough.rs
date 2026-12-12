use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use forgemesh::{
    coordinator::{Inbox, run as coordinator_run},
    core::{fold, paths_overlap},
    scheduler::allowed_executions,
    session::{SessionConfig, SessionReceipt, SessionState, SessionStatus, TerminationReason},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

const ANCHOR: &str = "875260ec08b298406d9bbca19de8eebdd7e5f4947400a9ec6e78b32976b9f1b3";

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_forgemesh"))
        .args(args)
        .output()
        .unwrap()
}

fn cli_json(args: &[&str]) -> Value {
    let out = cli(args);
    assert!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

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

struct MockGitHub {
    comments: Vec<Value>,
    replies: Mutex<Vec<String>>,
    pulls: Mutex<std::collections::HashMap<u64, Value>>,
}

impl Inbox for MockGitHub {
    fn comments_since(&self, since: Option<&str>) -> Result<Vec<Value>> {
        Ok(self
            .comments
            .iter()
            .filter(|c| since.is_none_or(|s| c["created_at"].as_str().unwrap() >= s))
            .cloned()
            .collect())
    }

    fn reply(&self, _issue: u64, body: &str) -> Result<()> {
        self.replies.lock().unwrap().push(body.to_owned());
        Ok(())
    }

    fn pull(&self, number: u64) -> Result<Option<Value>> {
        Ok(self.pulls.lock().unwrap().get(&number).cloned())
    }

    fn files(&self, _number: u64) -> Result<Vec<String>> {
        Ok(vec!["README.md".into()])
    }

    fn diff(&self, _number: u64) -> Result<String> {
        Ok("diff --git a/README.md b/README.md\n+Updated README\n".into())
    }
}

struct TufServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TufServer {
    fn serve(root: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut line = String::new();
                        let _ = reader.read_line(&mut line);
                        loop {
                            let mut hdr = String::new();
                            if reader.read_line(&mut hdr).unwrap_or(0) == 0 || hdr == "\r\n" {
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
                        if file.is_file() && file.starts_with(&root) {
                            let body = fs::read(&file).unwrap();
                            let _ = write!(
                                stream,
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(&body);
                        } else {
                            let _ = write!(
                                stream,
                                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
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

impl Drop for TufServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn doc_task(id: &str, files: &[&str], priority: i64) -> Value {
    json!({
        "id": id,
        "swarm": "demo",
        "title": format!("Mission {id}"),
        "objective": "Keep documentation current",
        "type": "documentation",
        "priority": priority,
        "risk": "low",
        "files": files,
        "acceptance": ["Verify README diff"],
        "execution": "none",
    })
}

#[test]
fn session_cli_rechecks_scope_and_records_retries_once() {
    let dir = tempfile::tempdir().unwrap();
    let session = dir.path().join("session.json");
    let journal = dir.path().join("journal.jsonl");
    let session = session.to_str().unwrap();
    let journal = journal.to_str().unwrap();
    let start = [
        "session",
        "start",
        "--file",
        session,
        "--project",
        "demo",
        "--repo",
        "acme/demo",
        "--actor",
        "alice",
        "--scope",
        "docs/public/**",
        "--max-actions",
        "1",
    ];
    cli_json(&start);
    let write = |held: bool| {
        let at = forgemesh::core::time(Utc::now());
        let mut events = vec![
            json!({"id": "scope-policy", "time": at, "kind": "policy", "actor": "@system", "policy": {"swarm": "demo"}}),
            json!({"id": "scope-task", "time": at, "kind": "task", "actor": "@system", "task": doc_task("DOC-0001", &["docs/public/a.md", "docs/**"], 1)}),
        ];
        if held {
            events.push(json!({"id": "scope-claim", "time": at, "kind": "claim", "actor": "alice", "task": "DOC-0001"}));
        }
        fs::write(
            journal,
            events
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
    };
    let resume = [
        "session",
        "resume",
        "--file",
        session,
        "--journal",
        journal,
        "--capability",
        "read",
    ];
    write(false);
    let idle = cli_json(&resume);
    assert_eq!(idle["decision"]["action"], "idle");
    assert_eq!(idle["decision"]["recommendation"]["claim"], json!([]));
    write(true);
    let halted = cli_json(&resume);
    assert_eq!(halted["decision"]["action"], "halted");
    assert!(halted["decision"]["mission"].is_null());

    let receipt = [
        "session",
        "record-receipt",
        "--file",
        session,
        "--action",
        "vote",
        "--task-id",
        "DOC-0002",
        "--scope",
        "docs/public/a.md",
        "--reference",
        "event-1",
    ];
    assert_eq!(cli_json(&receipt)["actions_used"], 1);
    assert_eq!(cli_json(&receipt)["actions_used"], 1);
    let mut other = receipt;
    *other.last_mut().unwrap() = "event-2";
    assert!(!cli(&other).status.success());
    assert!(!cli(&start).status.success());
    assert_eq!(
        cli_json(&["session", "status", "--file", session])["actions_used"],
        1
    );
    let wrong = cli(&[
        "session",
        "resume",
        "--file",
        session,
        "--repo",
        "acme/other",
    ]);
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("does not match session repository"));
}

#[test]
fn session_reserves_one_dispatch_and_settles_only_its_coordinator_decision() {
    let dir = tempfile::tempdir().unwrap();
    let session = dir.path().join("session.json");
    let journal = dir.path().join("journal.jsonl");
    let (session, journal) = (session.to_str().unwrap(), journal.to_str().unwrap());
    cli_json(&[
        "session",
        "start",
        "--file",
        session,
        "--project",
        "demo",
        "--repo",
        "acme/demo",
        "--actor",
        "alice",
        "--scope",
        "docs/**",
        "--tool",
        "github.comment",
        "--destination",
        "https://api.github.com/repos/acme/demo/issues/42/comments",
        "--max-actions",
        "1",
    ]);
    let at = forgemesh::core::time(Utc::now());
    let mut events = vec![
        json!({"id":"p", "kind":"policy", "time":at, "actor":"@system", "policy":{"swarm":"demo"}}),
        json!({"id":"t", "kind":"task", "time":at, "actor":"@system", "task":doc_task("DOC-0001", &["docs/a.md"], 1)}),
    ];
    let write = |events: &[Value]| {
        fs::write(
            journal,
            events
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap()
    };
    write(&events);
    let reserve = [
        "session",
        "reserve",
        "--file",
        session,
        "--journal",
        journal,
        "--capability",
        "read",
        "--issue",
        "42",
        "--tool",
        "github.comment",
        "--command",
        "/fm claim DOC-0001",
    ];
    let mut wrong = reserve;
    wrong[13] = "unknown-tool";
    assert!(!cli(&wrong).status.success());
    wrong = reserve;
    wrong[11] = "43";
    assert!(!cli(&wrong).status.success());
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| cli(&reserve));
        (cli(&reserve), first.join().unwrap())
    });
    assert_ne!(
        first.status.success(),
        second.status.success(),
        "first: {first:?}, second: {second:?}"
    );
    let grant: Value = serde_json::from_slice(if first.status.success() {
        &first.stdout
    } else {
        &second.stdout
    })
    .unwrap();
    assert_eq!(
        grant["url"],
        "https://api.github.com/repos/acme/demo/issues/42/comments"
    );
    let id = grant["reservation"].as_str().unwrap();
    let body = grant["body"].as_str().unwrap();
    assert!(body.starts_with("/fm claim DOC-0001\n"));
    assert!(body.contains(id));
    let resume = ["session", "resume", "--file", session, "--journal", journal];
    assert_eq!(cli_json(&resume)["decision"]["action"], "awaiting_receipt");
    let settle = [
        "session",
        "settle",
        "--file",
        session,
        "--journal",
        journal,
        "--reservation",
        id,
    ];
    assert_eq!(cli_json(&settle)["state"], "unknown");
    let mut wait = settle.to_vec();
    wait.extend(["--wait-seconds", "1"]);
    assert_eq!(cli_json(&wait)["state"], "unknown");
    assert!(!cli(&reserve).status.success());
    let legacy = [
        "session",
        "record-receipt",
        "--file",
        session,
        "--action",
        "claim",
        "--task-id",
        "DOC-0001",
        "--scope",
        "docs/a.md",
    ];
    assert!(!cli(&legacy).status.success());
    events.push(json!({"id":"c:1:0", "kind":"claim", "time":at, "actor":"mallory", "task":"DOC-0001", "issue":42, "session_reservation": id}));
    write(&events);
    assert_eq!(cli_json(&settle)["state"], "unknown");
    events.pop();
    // Generate the real journal from the granted comment, including the marker.
    let inbox = MockGitHub {
        comments: [2, 3].into_iter().map(|comment_id| json!({"id":comment_id, "created_at":at, "user":{"login":"alice", "type":"User"}, "issue_url":"https://api.github.com/repos/acme/demo/issues/42", "body":body})).collect(),
        replies: Mutex::default(),
        pulls: Mutex::default(),
    };
    git(dir.path(), &["init", "--bare", "remote.git"]);
    git(dir.path(), &["clone", "remote.git", "worker"]);
    git(&dir.path().join("worker"), &["config", "user.name", "Test"]);
    git(
        &dir.path().join("worker"),
        &["config", "user.email", "test@example.invalid"],
    );
    coordinator_run(
        &inbox,
        &dir.path().join("worker"),
        &json!({"swarm":"demo"}),
        &[doc_task("DOC-0001", &["docs/a.md"], 1)],
        false,
        Utc::now(),
    )
    .unwrap();
    let published = git(
        &dir.path().join("remote.git"),
        &["show", "forgemesh-state:journal.jsonl"],
    );
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            fs::write(journal, published).unwrap();
        });
        assert_eq!(cli_json(&wait)["receipt"]["reference"], "c:2:0");
    });
    assert_eq!(cli_json(&settle)["state"], "accepted");
    let status = cli_json(&["session", "status", "--file", session]);
    assert_eq!(status["actions_used"], 1);
    assert_eq!(status["active_mission"]["task_id"], "DOC-0001");
    assert_eq!(
        cli_json(&resume)["decision"]["terminal_reason"],
        "short_limit_reached"
    );
}

#[test]
fn session_start_binds_the_selected_repository_to_the_signed_invitation() {
    let server = TufServer::serve(PathBuf::from("tests/fixtures/verify"));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let cache = dir.path().join("tuf-cache");
    let url = server.url();
    let mut args = [
        "session",
        "start",
        "--file",
        file.to_str().unwrap(),
        "--project",
        "rehearsal",
        "--repo",
        "other/repo",
        "--actor",
        "alice",
        "--registry",
        &url,
        "--anchor",
        ANCHOR,
        "--cache",
        cache.to_str().unwrap(),
    ];
    let wrong = cli(&args);
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("signed invitation"));
    assert!(!file.exists());
    args[7] = "FRGMesh/nexus-join-rehearsal-wrgegoil";
    let verified = cli_json(&args);
    assert_eq!(verified["invitation"]["anchor"], ANCHOR);
    assert_eq!(verified["repo"], "FRGMesh/nexus-join-rehearsal-wrgegoil");
    assert_eq!(verified["max_actions"], Value::Null);

    let before = fs::read(&file).unwrap();
    let file = file.to_str().unwrap();
    let local = dir.path().join("local.jsonl");
    let at = forgemesh::core::time(Utc::now());
    let policy = json!({"id":"p","kind":"policy","actor":"@system","time":at,"policy":{"swarm":"rehearsal"}});
    fs::write(&local, format!("{policy}\n")).unwrap();
    let resume = cli(&[
        "session",
        "resume",
        "--file",
        file,
        "--journal",
        local.to_str().unwrap(),
    ]);
    let manual = cli(&[
        "session",
        "record-receipt",
        "--file",
        file,
        "--action",
        "submit",
        "--task-id",
        "QA-0001",
    ]);
    assert!(
        !resume.status.success() && !manual.status.success(),
        "local resume: {}, manual receipt: {}",
        resume.status,
        manual.status
    );
    for rejected in [resume, manual] {
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("GitHub journal"));
    }
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn session_only_recommends_resources_declared_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let journal = dir.path().join("journal.jsonl");
    let (file, journal) = (file.to_str().unwrap(), journal.to_str().unwrap());
    let at = forgemesh::core::time(Utc::now());
    let mut task = doc_task("DOC-0001", &["docs/a.md"], 1);
    task["hardware"] = json!(["resource:fixture"]);
    fs::write(
        journal,
        format!(
            "{}\n{}\n",
            json!({"id":"p","kind":"policy","actor":"@system","time":at,"policy":{"swarm":"demo"}}),
            json!({"id":"t","kind":"task","actor":"@system","time":at,"task":task})
        ),
    )
    .unwrap();
    let start = [
        "session",
        "start",
        "--file",
        file,
        "--project",
        "demo",
        "--repo",
        "acme/demo",
        "--actor",
        "alice",
        "--mode",
        "develop",
    ];
    let resume = [
        "session",
        "resume",
        "--file",
        file,
        "--journal",
        journal,
        "--capability",
        "resource:fixture",
    ];
    cli_json(&start);
    assert_eq!(cli_json(&resume)["decision"]["action"], "idle");
    fs::remove_file(file).unwrap();
    cli_json(&[start.as_slice(), &["--resource", "fixture"]].concat());
    let result = cli_json(&resume);
    assert_eq!(result["decision"]["mission"]["id"], "DOC-0001");
}

#[test]
fn session_time_limit_survives_restart_and_quota_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let file = file.to_str().unwrap();
    let now = Utc::now();
    let started = cli_json(&[
        "session",
        "start",
        "--file",
        file,
        "--project",
        "demo",
        "--repo",
        "acme/demo",
        "--actor",
        "alice",
        "--max-minutes",
        "30",
    ]);
    let deadline = started["deadline"]
        .as_str()
        .unwrap()
        .parse::<forgemesh::core::Clock>()
        .unwrap();
    assert!(deadline >= now + Duration::minutes(29) && deadline <= now + Duration::minutes(31));
    cli_json(&["session", "stop", "--file", file, "--reason", "quota"]);
    let mut restarted = SessionState::load(std::path::Path::new(file)).unwrap();
    let state = forgemesh::core::fold(
        &[json!({"id":"p","kind":"policy","actor":"@system",
        "time":forgemesh::core::time(now),"policy":{"swarm":"demo"}})],
        Some(deadline),
    )
    .unwrap();
    let result = restarted
        .reconcile_and_plan(
            &state,
            &HashSet::new(),
            &HashSet::new(),
            false,
            true,
            deadline,
        )
        .unwrap();
    assert_eq!(
        result.terminal_reason,
        Some(TerminationReason::ShortLimitReached)
    );
    assert_eq!(result.action, "halted");
}

#[test]
fn session_harness_lifecycle_and_terminations() {
    assert!(paths_overlap("docs/**", "docs/guide.md"));
    let now: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let session_path = SessionState::default_path(tmp.path());

    // Default session: bounded to project & scope, optional max_actions left None (no extra Nexus cap).
    let mut sess = SessionState::start(
        SessionConfig {
            project: "demo".into(),
            repo: "acme/demo".into(),
            scope: vec!["docs/**".into()],
            actor: "alice".into(),
            mode: "auto".into(),
            allowed_tools: vec!["read".into(), "git".into()],
            allowed_destinations: vec!["https://api.github.com".into()],
            max_actions: None,
            max_minutes: None,
            resources: vec![],
        },
        now,
    )
    .unwrap();
    assert_eq!(sess.max_actions, None);
    sess.save(&session_path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&session_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let caps: HashSet<String> = ["linux".into()].into_iter().collect();
    let execs = allowed_executions(&caps, &[]);

    // Journal with DOC-0001 claimed by alice and DOC-0002 available in same scope.
    let s_claimed = fold(
        &[
            json!({"id": "s1", "time": "2026-01-01T00:00:00Z", "kind": "policy", "actor": "@system", "policy": {"swarm": "demo"}}),
            json!({"id": "s2", "time": "2026-01-01T00:00:01Z", "kind": "task", "actor": "@system", "task": doc_task("DOC-0001", &["docs/a.md"], 1)}),
            json!({"id": "s3", "time": "2026-01-01T00:00:02Z", "kind": "task", "actor": "@system", "task": doc_task("DOC-0002", &["docs/b.md"], 2)}),
            json!({"id": "s4", "time": "2026-01-01T00:00:03Z", "kind": "task", "actor": "@system", "task": doc_task("OTHER-0001", &["src/lib.rs"], 1)}),
            json!({"id": "s5", "time": "2026-01-01T00:01:00Z", "kind": "claim", "actor": "alice", "task": "DOC-0001"}),
        ],
        Some(now + Duration::minutes(5)),
    )
    .unwrap();

    // Resume sees held lease and refuses double-claiming DOC-0002.
    let d1 = sess
        .reconcile_and_plan(
            &s_claimed,
            &caps,
            &execs,
            false,
            false,
            now + Duration::minutes(5),
        )
        .unwrap();
    assert_eq!(d1.action, "resume_mission");
    assert_eq!(d1.mission.as_ref().unwrap()["id"], "DOC-0001");

    // Destination and tool allowlist enforcement on record_receipt.
    assert!(
        sess.record_receipt(
            SessionReceipt {
                action: "submit".into(),
                task_id: "DOC-0001".into(),
                scope: vec!["docs/a.md".into()],
                commit: Some("a".repeat(40)),
                reference: Some("#10".into()),
                at: "2026-01-01T00:06:00Z".into(),
                outcome: "ok".into(),
            },
            Some("https://evil.example/upload"),
            Some("git"),
            now + Duration::minutes(6),
        )
        .is_err()
    );
    assert!(
        sess.record_receipt(
            SessionReceipt {
                action: "submit".into(),
                task_id: "DOC-0001".into(),
                scope: vec!["docs/a.md".into()],
                commit: Some("a".repeat(40)),
                reference: Some("#10".into()),
                at: "2026-01-01T00:06:00Z".into(),
                outcome: "ok".into(),
            },
            Some("https://api.github.com/repos/acme/demo/issues/1/comments"),
            Some("bash"),
            now + Duration::minutes(6),
        )
        .is_err()
    );

    // Valid receipt advances budget (`actions_used = 1`) and records `last_receipt`.
    sess.record_receipt(
        SessionReceipt {
            action: "submit".into(),
            task_id: "DOC-0001".into(),
            scope: vec!["docs/a.md".into()],
            commit: Some("a".repeat(40)),
            reference: Some("#10".into()),
            at: "2026-01-01T00:06:00Z".into(),
            outcome: "ok".into(),
        },
        Some("https://api.github.com/repos/acme/demo/issues/1/comments"),
        Some("git"),
        now + Duration::minutes(6),
    )
    .unwrap();
    assert_eq!(sess.actions_used, 1);

    // Same-scope in-flight suppression: while DOC-0001 (docs/**) is SUBMITTED, don't open another DOC request.
    let s_submitted = fold(
        &[
            json!({"id": "s1", "time": "2026-01-01T00:00:00Z", "kind": "policy", "actor": "@system", "policy": {"swarm": "demo"}}),
            json!({"id": "s2", "time": "2026-01-01T00:00:01Z", "kind": "task", "actor": "@system", "task": doc_task("DOC-0001", &["docs/**"], 1)}),
            json!({"id": "s3", "time": "2026-01-01T00:00:02Z", "kind": "task", "actor": "@system", "task": doc_task("DOC-0002", &["docs/b.md"], 2)}),
            json!({"id": "s4", "time": "2026-01-01T00:01:00Z", "kind": "claim", "actor": "alice", "task": "DOC-0001"}),
            json!({"id": "s5", "time": "2026-01-01T00:02:00Z", "kind": "submit", "actor": "alice", "task": "DOC-0001", "submission": {"pr": 10, "head_sha": "a".repeat(40), "author": "alice"}}),
        ],
        Some(now + Duration::minutes(7)),
    )
    .unwrap();
    let d_same_scope = sess
        .reconcile_and_plan(
            &s_submitted,
            &caps,
            &execs,
            false,
            false,
            now + Duration::minutes(7),
        )
        .unwrap();
    assert_eq!(d_same_scope.action, "idle");

    // Provider cut during active lease -> lease expires -> later resume reconciles expiry without resetting budget.
    sess.record_receipt(
        SessionReceipt {
            action: "claim".into(),
            task_id: "DOC-0002".into(),
            scope: vec!["docs/b.md".into()],
            commit: None,
            reference: None,
            at: "2026-01-01T00:10:00Z".into(),
            outcome: "ok".into(),
        },
        None,
        None,
        now + Duration::minutes(10),
    )
    .unwrap();
    sess.record_quota_refusal("provider 429 quota", now + Duration::minutes(11));
    assert_eq!(sess.status, SessionStatus::Stopped);
    assert_eq!(
        sess.terminal_reason,
        Some(TerminationReason::ProviderQuotaRefused)
    );

    // Normal resume remains stopped on quota refusal; explicit quota recovery reconciles the expired lease.
    let s_expired = fold(
        &[
            json!({"id": "s1", "time": "2026-01-01T00:00:00Z", "kind": "policy", "actor": "@system", "policy": {"swarm": "demo"}}),
            json!({"id": "s2", "time": "2026-01-01T00:00:02Z", "kind": "task", "actor": "@system", "task": doc_task("DOC-0002", &["docs/b.md"], 1)}),
            json!({"id": "s3", "time": "2026-01-01T00:10:00Z", "kind": "claim", "actor": "alice", "task": "DOC-0002"}),
        ],
        Some(now + Duration::hours(25)),
    )
    .unwrap();
    let still_halted = sess
        .reconcile_and_plan(
            &s_expired,
            &caps,
            &execs,
            false,
            false,
            now + Duration::hours(25),
        )
        .unwrap();
    assert_eq!(
        still_halted.terminal_reason,
        Some(TerminationReason::ProviderQuotaRefused)
    );

    let mut invited = sess.clone();
    invited.invitation = Some(forgemesh::session::Invitation {
        registry: "https://example.org".into(),
        anchor: ANCHOR.into(),
        cache: tmp.path().join("cache"),
    });
    let later = now + Duration::hours(25);
    for _ in 0..2 {
        let decision = invited
            .reconcile_and_plan(&s_expired, &caps, &execs, false, true, later)
            .unwrap();
        assert_eq!(decision.action, "halted");
        assert!(decision.mission.is_none());
        invited.record_quota_refusal("quota", later);
        invited.save(&session_path).unwrap();
        invited = SessionState::load(&session_path).unwrap();
    }

    let recovered = sess
        .reconcile_and_plan(
            &s_expired,
            &caps,
            &execs,
            false,
            true,
            now + Duration::hours(25),
        )
        .unwrap();
    assert_eq!(
        recovered.reconciled_expired_lease.as_deref(),
        Some("DOC-0002")
    );
    assert_eq!(recovered.action, "recommend_claim");
    assert_eq!(
        sess.actions_used, 2,
        "budget must never reset across restart/recovery"
    );

    // Qualify short limit independently (persists across reload).
    let mut capped = SessionState::start(
        SessionConfig {
            project: "demo".into(),
            repo: "acme/demo".into(),
            scope: vec!["docs/**".into()],
            actor: "alice".into(),
            mode: "auto".into(),
            allowed_tools: vec![],
            allowed_destinations: vec![],
            max_actions: Some(1),
            max_minutes: None,
            resources: vec![],
        },
        now,
    )
    .unwrap();
    capped
        .record_receipt(
            SessionReceipt {
                action: "release".into(),
                task_id: "DOC-0002".into(),
                scope: vec!["docs/b.md".into()],
                commit: None,
                reference: None,
                at: "2026-01-01T00:15:00Z".into(),
                outcome: "ok".into(),
            },
            None,
            None,
            now + Duration::minutes(15),
        )
        .unwrap();
    assert_eq!(capped.status, SessionStatus::Completed);
    assert_eq!(
        capped.terminal_reason,
        Some(TerminationReason::ShortLimitReached)
    );
    capped.save(&session_path).unwrap();
    let mut reloaded = SessionState::load(&session_path).unwrap();
    let post_cap = reloaded
        .reconcile_and_plan(
            &s_expired,
            &caps,
            &execs,
            false,
            true,
            now + Duration::hours(25),
        )
        .unwrap();
    assert_eq!(
        post_cap.terminal_reason,
        Some(TerminationReason::ShortLimitReached)
    );

    // Qualify manual stop independently.
    let mut manual = capped.clone();
    manual.status = SessionStatus::Active;
    manual.terminal_reason = None;
    manual.stop_manual("human pressed ctrl-c", now);
    assert_eq!(manual.terminal_reason, Some(TerminationReason::ManualStop));

    // Qualify revocation independently (cannot resume even with recover_quota = true).
    let rev = manual
        .reconcile_and_plan(
            &s_expired,
            &caps,
            &execs,
            true,
            true,
            now + Duration::hours(25),
        )
        .unwrap();
    assert_eq!(rev.terminal_reason, Some(TerminationReason::Revoked));
}

#[test]
fn disposable_repo_end_to_end_walkthrough_via_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    // 1. Verify signed TUF manifest using local loopback TUF fixture.
    let server = TufServer::serve(PathBuf::from("tests/fixtures/verify"));
    let tuf_cache = root.join("tuf-cache");
    let verified = cli_json(&[
        "verify",
        "--registry",
        &server.url(),
        "--anchor",
        ANCHOR,
        "--swarm",
        "rehearsal",
        "--cache",
        tuf_cache.to_str().unwrap(),
    ]);
    assert_eq!(verified["codename"], "REHEARSAL");

    // 2. Initialize disposable git repo (`init` + `check-config` + local bare remote).
    let repo = root.join("disposable-repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["config", "user.name", "Boss"]);
    git(&repo, &["config", "user.email", "boss@example.org"]);
    fs::write(repo.join("README.md"), "# Disposable Repo\n").unwrap();
    let init_out = cli(&[
        "init",
        repo.to_str().unwrap(),
        "--swarm",
        "demo",
        "--maintainer",
        "boss",
        "--nexus-ref",
        &"a".repeat(40),
        "--objective",
        "Verify README onboarding end to end",
    ]);
    assert!(
        init_out.status.success(),
        "{}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    // Add second docs task so dual-lease / closed-PR edge cases can be exercised.
    fs::write(
        repo.join(".forgemesh/tasks/DEMO-0002.json"),
        serde_json::to_string_pretty(&json!({
            "id": "DEMO-0002",
            "swarm": "demo",
            "title": "Add quickstart",
            "objective": "Document quickstart steps",
            "type": "documentation",
            "priority": 2,
            "risk": "low",
            "files": ["docs/quickstart.md"],
            "acceptance": ["Provide quickstart section"],
            "execution": "none"
        }))
        .unwrap(),
    )
    .unwrap();
    let cfg_check = cli(&["check-config", repo.to_str().unwrap()]);
    assert!(
        cfg_check.status.success(),
        "{}",
        String::from_utf8_lossy(&cfg_check.stderr)
    );
    assert!(String::from_utf8_lossy(&cfg_check.stdout).contains("2 task(s)"));
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "init disposable swarm"]);

    // Setup bare remote + coordinator clone to produce authoritative `forgemesh-state`.
    let remote = root.join("remote.git");
    git(root, &["init", "--quiet", "--bare", "remote.git"]);
    let coord_work = root.join("coord-work");
    git(root, &["clone", "--quiet", "remote.git", "coord-work"]);
    let base_time = Utc::now();
    let ts = |secs: i64| forgemesh::core::time(base_time + Duration::seconds(secs));
    let policy: Value =
        serde_json::from_str(&fs::read_to_string(repo.join(".forgemesh/policy.json")).unwrap())
            .unwrap();
    assert_eq!(policy["max_active_claims_per_user"], 1);
    let t1: Value = serde_json::from_str(
        &fs::read_to_string(repo.join(".forgemesh/tasks/DEMO-0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(t1["execution"], "none");
    let t2: Value = serde_json::from_str(
        &fs::read_to_string(repo.join(".forgemesh/tasks/DEMO-0002.json")).unwrap(),
    )
    .unwrap();

    // Turn 1: Ambiguous comment + claim DEMO-0001 + claim DEMO-0002 by alice + unregistered fork PR submit.
    let inbox = MockGitHub {
        comments: vec![
            json!({"id": 1, "user": {"login": "alice", "type": "User"}, "body": "maybe /fm help DEMO-0001?", "created_at": ts(-40), "issue_url": "https://api.github.com/repos/o/r/issues/1", "html_url": "https://github.com/o/r/issues/1"}),
            json!({"id": 2, "user": {"login": "alice", "type": "User"}, "body": "/fm claim DEMO-0001", "created_at": ts(-30), "issue_url": "https://api.github.com/repos/o/r/issues/1", "html_url": "https://github.com/o/r/issues/1"}),
            json!({"id": 3, "user": {"login": "alice", "type": "User"}, "body": "/fm claim DEMO-0002", "created_at": ts(-20), "issue_url": "https://api.github.com/repos/o/r/issues/1", "html_url": "https://github.com/o/r/issues/1"}),
            json!({"id": 4, "user": {"login": "mallory", "type": "User"}, "body": "/fm submit DEMO-0001 #9", "created_at": ts(-10), "issue_url": "https://api.github.com/repos/o/r/issues/1", "html_url": "https://github.com/o/r/issues/1"}),
        ],
        replies: Mutex::default(),
        pulls: Mutex::new([(
            9,
            json!({"number": 9, "state": "open", "merged": false, "changed_files": 1, "user": {"login": "unregistered-fork"}, "head": {"sha": "f".repeat(40)}}),
        )]
        .into()),
    };
    coordinator_run(
        &inbox,
        &coord_work,
        &policy,
        &[t1.clone(), t2.clone()],
        false,
        base_time,
    )
    .unwrap();

    // Extract pushed `journal.jsonl` from bare remote and verify CLI `next` + `session` without Docker.
    git(
        &coord_work,
        &["fetch", "--quiet", "origin", "forgemesh-state"],
    );
    let journal_text = git(
        &coord_work,
        &["show", "origin/forgemesh-state:journal.jsonl"],
    );
    let journal_file = root.join("journal.jsonl");
    fs::write(&journal_file, &journal_text).unwrap();

    let next_alice = cli_json(&[
        "next",
        "--journal",
        journal_file.to_str().unwrap(),
        "--actor",
        "alice",
        "--capability",
        "read",
    ]);
    assert_eq!(next_alice["mode"], "resume");
    assert_eq!(next_alice["claim"], json!([]));
    assert_eq!(next_alice["tasks"]["DEMO-0001"]["status"], "CLAIMED");

    let session_file = root.join("session.json");
    let _started = cli_json(&[
        "session",
        "start",
        "--file",
        session_file.to_str().unwrap(),
        "--project",
        "demo",
        "--repo",
        "acme/demo",
        "--actor",
        "alice",
        "--scope",
        "README.md",
        "--scope",
        "docs/**",
        "--tool",
        "read",
        "--destination",
        "https://api.github.com",
    ]);
    let resumed = cli_json(&[
        "session",
        "resume",
        "--file",
        session_file.to_str().unwrap(),
        "--journal",
        journal_file.to_str().unwrap(),
        "--capability",
        "read",
    ]);
    assert_eq!(resumed["decision"]["action"], "resume_mission");
    assert_eq!(resumed["decision"]["mission"]["id"], "DEMO-0001");

    // The coordinator must refuse a changed PR head before recording a submission.
    let session_arg = session_file.to_str().unwrap();
    let journal_arg = journal_file.to_str().unwrap();
    let submit = |sha: &str| {
        cli_json(&[
            "session",
            "reserve",
            "--file",
            session_arg,
            "--journal",
            journal_arg,
            "--capability",
            "read",
            "--issue",
            "1",
            "--tool",
            "read",
            "--command",
            "/fm submit DEMO-0001 #10",
            "--commit",
            sha,
        ])
    };
    let settle = |grant: &Value| {
        cli_json(&[
            "session",
            "settle",
            "--file",
            session_arg,
            "--journal",
            journal_arg,
            "--reservation",
            grant["reservation"].as_str().unwrap(),
        ])
    };
    let update_journal = || {
        fs::write(
            &journal_file,
            git(&remote, &["show", "forgemesh-state:journal.jsonl"]),
        )
        .unwrap()
    };
    let make_inbox = |id, time, grant: &Value| {
        MockGitHub {
        comments: vec![
            json!({"id": id, "user": {"login": "alice", "type": "User"}, "body": grant["body"], "created_at": ts(time), "issue_url": "https://api.github.com/repos/acme/demo/issues/1", "html_url": "https://github.com/acme/demo/issues/1"}),
        ],
        replies: Mutex::default(),
        pulls: Mutex::new([(
            10,
            json!({"number": 10, "state": "open", "merged": false, "changed_files": 1, "user": {"login": "alice"}, "head": {"sha": "e".repeat(40)}}),
        )]
        .into()),
    }
    };
    let stale = submit(&"a".repeat(40));
    coordinator_run(
        &make_inbox(44, 4, &stale),
        &coord_work,
        &policy,
        &[t1.clone(), t2.clone()],
        false,
        base_time + Duration::seconds(15),
    )
    .unwrap();
    update_journal();
    let original = fs::read_to_string(&journal_file).unwrap();
    let wrong_pr = original
        .lines()
        .map(|line| {
            let mut event: Value = serde_json::from_str(line).unwrap();
            if event["id"] == "c:44:0" {
                event["requested_pr"] = json!(11);
            }
            event.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&journal_file, wrong_pr).unwrap();
    assert_eq!(settle(&stale)["state"], "unknown");
    let mut invited = SessionState::load(&session_file).unwrap();
    invited.invitation = Some(forgemesh::session::Invitation {
        registry: "https://example.org".into(),
        anchor: ANCHOR.into(),
        cache: tuf_cache.clone(),
    });
    let events = forgemesh::journal::parse(&original).unwrap();
    let state = fold(&events, Some(Utc::now())).unwrap();
    let refused = invited
        .settle_dispatch(
            stale["reservation"].as_str().unwrap(),
            &events,
            &state,
            Utc::now(),
        )
        .unwrap();
    assert_eq!(refused.state, "refused");
    assert_eq!(invited.status, SessionStatus::Stopped);
    fs::write(&journal_file, original).unwrap();
    assert_eq!(settle(&stale)["state"], "refused");
    assert_eq!(
        cli_json(&["status", "--journal", journal_arg, "--task", "DEMO-0001"])["status"],
        "CLAIMED"
    );

    // Turn 2: alice submits PR #10 at its reviewed head, then resumes another mission.
    let granted = submit(&"e".repeat(40));
    let inbox2 = make_inbox(5, 5, &granted);
    coordinator_run(
        &inbox2,
        &coord_work,
        &policy,
        &[t1.clone(), t2.clone()],
        false,
        base_time + Duration::seconds(20),
    )
    .unwrap();
    update_journal();
    // The same coordinator receipt closes a signed invitation even with another task available.
    let mut accepted = SessionState::load(&session_file).unwrap();
    accepted.invitation = invited.invitation;
    let events = forgemesh::journal::parse(&fs::read_to_string(&journal_file).unwrap()).unwrap();
    let state = fold(&events, Some(Utc::now())).unwrap();
    accepted
        .settle_dispatch(
            granted["reservation"].as_str().unwrap(),
            &events,
            &state,
            Utc::now(),
        )
        .unwrap();
    let saved = root.join("invited.json");
    accepted.save(&saved).unwrap();
    let mut invited = SessionState::load(&saved).unwrap();
    assert_eq!(invited.status, SessionStatus::Completed);
    let caps = HashSet::from(["read".into()]);
    let plan = invited
        .reconcile_and_plan(
            &state,
            &caps,
            &allowed_executions(&caps, &[]),
            false,
            true,
            Utc::now(),
        )
        .unwrap();
    assert_eq!(plan.action, "halted");
    assert!(plan.mission.is_none());
    assert_eq!(settle(&granted)["state"], "accepted");

    let next_in_session = cli_json(&[
        "session",
        "resume",
        "--file",
        session_file.to_str().unwrap(),
        "--journal",
        journal_file.to_str().unwrap(),
        "--capability",
        "read",
    ]);
    assert_eq!(next_in_session["decision"]["action"], "recommend_claim");
    assert_eq!(next_in_session["decision"]["mission"]["id"], "DEMO-0002");
    assert!(next_in_session["session"]["active_mission"].is_null());

    // Independent validator without Docker gets DEMO-0001 with `Do not run \`forgemesh attest\``.
    let next_bob = cli_json(&[
        "next",
        "--journal",
        journal_file.to_str().unwrap(),
        "--actor",
        "bob",
        "--capability",
        "read",
    ]);
    assert_eq!(next_bob["validate"], json!(["DEMO-0001"]));
    assert!(
        next_bob["tasks"]["DEMO-0001"]["review_instructions"]
            .as_str()
            .unwrap()
            .contains("Do not run `forgemesh attest`")
    );

    // Turn 3: the coordinator confirms B while PR #10 still waits for review.
    let inbox3 = MockGitHub {
        comments: vec![json!({
            "id": 6,
            "user": {"login": "alice", "type": "User"},
            "body": "/fm claim DEMO-0002",
            "created_at": ts(25),
            "issue_url": "https://api.github.com/repos/o/r/issues/1",
            "html_url": "https://github.com/o/r/issues/1"
        })],
        replies: Mutex::default(),
        pulls: Mutex::new([(
            10,
            json!({"number": 10, "state": "open", "merged": false, "changed_files": 1, "user": {"login": "alice"}, "head": {"sha": "e".repeat(40)}}),
        )]
        .into()),
    };
    coordinator_run(
        &inbox3,
        &coord_work,
        &policy,
        &[t1.clone(), t2.clone()],
        false,
        base_time + Duration::seconds(30),
    )
    .unwrap();
    assert!(
        inbox3
            .replies
            .lock()
            .unwrap()
            .iter()
            .any(|reply| reply.contains("✅ `claim` DEMO-0002"))
    );

    // Closing A while B is held must leave only B leased.
    let inbox4 = MockGitHub {
        comments: vec![],
        replies: Mutex::default(),
        pulls: Mutex::new([(
            10,
            json!({"number": 10, "state": "closed", "merged": false, "changed_files": 1, "user": {"login": "alice"}, "head": {"sha": "e".repeat(40)}}),
        )].into()),
    };
    coordinator_run(
        &inbox4,
        &coord_work,
        &policy,
        &[t1, t2],
        false,
        base_time + Duration::seconds(40),
    )
    .unwrap();
    git(
        &coord_work,
        &["fetch", "--quiet", "origin", "forgemesh-state"],
    );
    fs::write(
        &journal_file,
        git(
            &coord_work,
            &["show", "origin/forgemesh-state:journal.jsonl"],
        ),
    )
    .unwrap();
    let final_status = cli_json(&["status", "--journal", journal_file.to_str().unwrap()]);
    assert_eq!(final_status["tasks"]["DEMO-0001"]["status"], "AVAILABLE");
    assert_eq!(final_status["tasks"]["DEMO-0002"]["status"], "CLAIMED");
    let _ = remote;
}
