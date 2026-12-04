use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use forgemesh::{
    cases::export_public_cases,
    coordinator::{Inbox, run},
    core::{SYSTEM, fold},
    dashboard::summarize,
    evidence::{EvidenceStore, decide_observation, record_observation},
    overlap::detect,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, process::Command, sync::Mutex};

fn git(dir: &Path, args: &[&str]) -> String {
    let r = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8(r.stdout).unwrap()
}

struct MockInbox {
    input: Vec<Value>,
    replies: Mutex<Vec<String>>,
    files_by_pr: BTreeMap<u64, Vec<String>>,
}

impl Inbox for MockInbox {
    fn comments_since(&self, since: Option<&str>) -> Result<Vec<Value>> {
        Ok(self
            .input
            .iter()
            .filter(|c| since.is_none_or(|s| c["created_at"].as_str().unwrap() >= s))
            .cloned()
            .collect())
    }
    fn reply(&self, issue: u64, body: &str) -> Result<()> {
        assert_eq!(issue, 1);
        self.replies.lock().unwrap().push(body.into());
        Ok(())
    }
    fn pull(&self, number: u64) -> Result<Option<Value>> {
        Ok(Some(json!({
            "number": number,
            "state": "open",
            "merged": false,
            "user": {"login": "alice"},
            "head": {"sha": "a".repeat(40)}
        })))
    }
    fn files(&self, number: u64) -> Result<Vec<String>> {
        Ok(self.files_by_pr.get(&number).cloned().unwrap_or_default())
    }
    fn diff(&self, _: u64) -> Result<String> {
        Ok("diff --git a/README.md b/README.md\n-a\n+b\n".into())
    }
}

fn setup_worktree(dir: &Path) -> std::path::PathBuf {
    git(dir, &["init", "--quiet", "--bare", "remote.git"]);
    git(dir, &["clone", "--quiet", "remote.git", "work"]);
    let work = dir.join("work");
    git(&work, &["config", "user.name", "Test"]);
    git(&work, &["config", "user.email", "t@e"]);
    work
}

#[test]
fn lease_reminder_fires_once_under_twenty_percent_remaining() {
    let tmp = tempfile::tempdir().unwrap();
    let work = setup_worktree(tmp.path());
    let start: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let policy = json!({"swarm": "test", "lease_hours": 10});
    let tasks = [json!({
        "id": "NX-0001",
        "swarm": "test",
        "type": "research",
        "priority": 1,
        "risk": "low",
        "files": ["src/**"]
    })];
    let inbox = MockInbox {
        input: vec![json!({
            "id": 1,
            "user": {"login": "alice", "type": "User"},
            "body": "/fm claim NX-0001",
            "created_at": "2026-01-01T00:00:00Z",
            "issue_url": "https://api.github.com/repos/o/r/issues/1",
            "html_url": "https://github.com/o/r/issues/1"
        })],
        replies: Mutex::default(),
        files_by_pr: BTreeMap::new(),
    };

    // Claim at t=0 -> 1 reply (claim acceptance), no reminder yet (100% remaining).
    run(&inbox, &work, &policy, &tasks, true, start).unwrap();
    assert_eq!(inbox.replies.lock().unwrap().len(), 1);

    // At +5h (50% remaining): still no reminder.
    run(
        &inbox,
        &work,
        &policy,
        &tasks,
        true,
        start + Duration::hours(5),
    )
    .unwrap();
    assert_eq!(inbox.replies.lock().unwrap().len(), 1);

    // At +8h30m (15% < 20% remaining): reminder fires once.
    run(
        &inbox,
        &work,
        &policy,
        &tasks,
        true,
        start + Duration::hours(8) + Duration::minutes(30),
    )
    .unwrap();
    let replies = inbox.replies.lock().unwrap().clone();
    assert_eq!(replies.len(), 2);
    assert!(replies[1].contains("Lease reminder for `NX-0001` (@alice)"));

    // Subsequent poll before expiry does not duplicate the reminder.
    run(
        &inbox,
        &work,
        &policy,
        &tasks,
        true,
        start + Duration::hours(9),
    )
    .unwrap();
    assert_eq!(inbox.replies.lock().unwrap().len(), 2);
}

#[test]
fn dashboard_overlap_and_case_export_work_on_state_snapshot() {
    let now: DateTime<Utc> = "2026-01-01T12:00:00Z".parse().unwrap();
    let policy = json!({
        "swarm": "nexus",
        "maintainers": ["boss"],
        "required_approvals": 1,
        "protected_paths": [".github/**"]
    });
    let tasks = [
        json!({"id": "NX-0001", "swarm": "nexus", "title": "Docs", "objective": "Fix README", "type": "documentation", "priority": 1, "risk": "low", "files": ["docs/readme.md"]}),
        json!({"id": "NX-0002", "swarm": "nexus", "title": "CLI", "objective": "Update CLI", "type": "developer", "priority": 1, "risk": "low", "files": ["src/**"]}),
    ];
    let events = vec![
        json!({"kind": "policy", "id": "p1", "actor": SYSTEM, "time": "2026-01-01T09:00:00Z", "policy": policy}),
        json!({"kind": "task", "id": "t1", "actor": SYSTEM, "time": "2026-01-01T09:00:00Z", "task": tasks[0]}),
        json!({"kind": "task", "id": "t2", "actor": SYSTEM, "time": "2026-01-01T09:00:00Z", "task": tasks[1]}),
        json!({"kind": "claim", "id": "e1", "task": "NX-0001", "actor": "alice", "time": "2026-01-01T10:00:00Z"}),
        json!({"kind": "submit", "id": "e2", "task": "NX-0001", "actor": "alice", "time": "2026-01-01T11:00:00Z", "submission": {"pr": 11, "head_sha": "a".repeat(40), "author": "alice", "violations": []}}),
        json!({"kind": "vote", "id": "e3", "task": "NX-0001", "actor": "bob", "verdict": "pass", "sha": "a".repeat(40), "evidence": "https://example.org/log", "time": "2026-01-01T11:10:00Z"}),
        json!({"kind": "claim", "id": "e4", "task": "NX-0002", "actor": "carol", "time": "2026-01-01T10:05:00Z"}),
        json!({"kind": "submit", "id": "e5", "task": "NX-0002", "actor": "carol", "time": "2026-01-01T11:30:00Z", "submission": {"pr": 12, "head_sha": "b".repeat(40), "author": "carol", "violations": [".github/workflows/ci.yml"]}}),
    ];
    let state = fold(&events, Some(now)).unwrap();
    let snapshot = state.snapshot();

    // Dashboard summary matches schema and flags protected-path / ready-to-merge attention items.
    let dash = summarize(&snapshot, now).unwrap();
    assert_eq!(dash["total_tasks"], 2);
    assert_eq!(dash["validation_queue"], 1); // NX-0002 is SUBMITTED; NX-0001 is READY_TO_MERGE
    assert_eq!(dash["validation_queue_age_seconds"], 1800);
    assert_eq!(dash["needs_human_decision"].as_array().unwrap().len(), 2);

    // Overlap detection flags NX-0001 <-> NX-0002 sharing docs/guide.md.
    let mut pr_files = BTreeMap::new();
    pr_files.insert("11".into(), vec!["docs/guide.md".into()]);
    pr_files.insert(
        "12".into(),
        vec![".github/workflows/ci.yml".into(), "docs/guide.md".into()],
    );
    let overlap = detect(&state, &pr_files);
    assert_eq!(overlap["active_submissions"], 2);
    let conflicts = overlap["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["task_a"], "NX-0001");
    assert_eq!(conflicts[0]["task_b"], "NX-0002");

    // Case exporter includes public evidence linked by issue/commit and omits private evidence.
    let mut store = EvidenceStore::new("nexus");
    let pub_rec = record_observation(
        &mut store,
        None,
        "ev-pub",
        "Guide verified",
        vec!["docs/**".into()],
        &"a".repeat(40),
        vec!["docs/guide.md".into()],
        vec![],
        "bob",
        "manual check",
        "supported",
        "public",
        30,
        now,
    )
    .unwrap();
    decide_observation(
        &mut store,
        "ev-pub",
        "accepted",
        "clean",
        "boss",
        &pub_rec.artifact_digest,
        Some("NX-0001".into()),
        now,
    )
    .unwrap();
    record_observation(
        &mut store,
        None,
        "ev-priv",
        "Internal triage note",
        vec!["docs/**".into()],
        &"a".repeat(40),
        vec!["docs/guide.md".into()],
        vec![],
        "boss",
        "triage",
        "inconclusive",
        "private",
        30,
        now,
    )
    .unwrap();

    let exported = export_public_cases(&state, Some(&store), "NX-0001", None, now).unwrap();
    let cases = exported["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0]["id"], "NX-0001");
    assert_eq!(cases[0]["evidence"].as_array().unwrap().len(), 1);
    assert_eq!(cases[0]["evidence"][0]["id"], "ev-pub");

    let tmp = tempfile::tempdir().unwrap();
    let journal = tmp.path().join("journal.jsonl");
    let write = |events: &[Value]| {
        std::fs::write(
            &journal,
            events
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap()
    };
    write(&events);
    let export = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_forgemesh"))
            .args(["export-cases", "--journal", journal.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap()
    };
    let unapproved = export(&[]);
    assert!(!unapproved.status.success());
    assert!(unapproved.stdout.is_empty());
    let preview = export(&["--preview", "--case", "NX-0001"]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let preview: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(preview["publication"], "preview");
    assert_eq!(preview["cases"].as_array().unwrap().len(), 1);
    assert_eq!(preview["cases"][0]["id"], "NX-0001");
    let digest = preview["sha256"].as_str().unwrap();
    let approved = export(&["--case", "NX-0001", "--approve-digest", digest]);
    assert!(
        approved.status.success(),
        "{}",
        String::from_utf8_lossy(&approved.stderr)
    );
    let approved: Value = serde_json::from_slice(&approved.stdout).unwrap();
    assert_eq!(approved["cases"], preview["cases"]);
    let mut edited = events;
    edited[1]["task"]["title"] = json!("Edited after review");
    write(&edited);
    let refused = export(&["--case", "NX-0001", "--approve-digest", digest]);
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
}

#[test]
fn coordinator_publishes_dashboard_json_warns_on_overlap_and_tracks_changes_requested_pr_updates() {
    let tmp = tempfile::tempdir().unwrap();
    let work = setup_worktree(tmp.path());
    let start: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let policy = json!({"swarm": "test", "maintainers": ["boss"], "required_passes": {"low": 1}});
    let tasks = [
        json!({"id": "NX-0001", "swarm": "test", "title": "Docs", "objective": "Fix A", "type": "developer", "priority": 1, "risk": "low", "files": ["a.md"]}),
        json!({"id": "NX-0002", "swarm": "test", "title": "Code", "objective": "Fix B", "type": "developer", "priority": 1, "risk": "low", "files": ["b.rs"]}),
    ];

    struct DynamicInbox {
        comments: Mutex<Vec<Value>>,
        replies: Mutex<Vec<String>>,
        prs: Mutex<BTreeMap<u64, Value>>,
        files: BTreeMap<u64, Vec<String>>,
    }
    impl Inbox for DynamicInbox {
        fn comments_since(&self, _: Option<&str>) -> Result<Vec<Value>> {
            Ok(self.comments.lock().unwrap().clone())
        }
        fn reply(&self, _: u64, body: &str) -> Result<()> {
            self.replies.lock().unwrap().push(body.to_owned());
            Ok(())
        }
        fn pull(&self, n: u64) -> Result<Option<Value>> {
            Ok(self.prs.lock().unwrap().get(&n).cloned())
        }
        fn files(&self, n: u64) -> Result<Vec<String>> {
            Ok(self.files.get(&n).cloned().unwrap_or_default())
        }
        fn diff(&self, n: u64) -> Result<String> {
            Ok(format!("diff --git a/f{n} b/f{n}\n+change{n}\n"))
        }
    }

    let mut prs = BTreeMap::new();
    prs.insert(
        10,
        json!({"number": 10, "state": "open", "merged": false, "changed_files": 1, "user": {"login": "alice"}, "head": {"sha": "a".repeat(40)}, "base": {"ref": "main"}}),
    );
    prs.insert(
        11,
        json!({"number": 11, "state": "open", "merged": false, "changed_files": 1, "user": {"login": "bob"}, "head": {"sha": "b".repeat(40)}, "base": {"ref": "main"}}),
    );
    let mut files = BTreeMap::new();
    files.insert(10, vec!["shared.md".into()]);
    files.insert(11, vec!["shared.md".into()]);

    let inbox = DynamicInbox {
        comments: Mutex::new(vec![
            json!({"id": 1, "user": {"login": "alice", "type": "User"}, "body": "/fm claim NX-0001\n/fm submit NX-0001 #10", "created_at": "2026-01-01T00:01:00Z", "issue_url": "https://api.github.com/repos/o/r/issues/1"}),
            json!({"id": 2, "user": {"login": "bob", "type": "User"}, "body": "/fm claim NX-0002\n/fm submit NX-0002 #11", "created_at": "2026-01-01T00:02:00Z", "issue_url": "https://api.github.com/repos/o/r/issues/1"}),
        ]),
        replies: Mutex::default(),
        prs: Mutex::new(prs),
        files,
    };

    run(
        &inbox,
        &work,
        &policy,
        &tasks,
        true,
        start + Duration::minutes(5),
    )
    .unwrap();

    // dashboard.json is published automatically onto forgemesh-state and passes schema.
    let dash: Value = serde_json::from_str(&git(
        &tmp.path().join("remote.git"),
        &["show", "forgemesh-state:dashboard.json"],
    ))
    .unwrap();
    assert_eq!(dash["total_tasks"], 2);
    assert_eq!(dash["validation_queue"], 2);
    assert!(
        inbox
            .replies
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("Overlapping active submission")),
        "expected overlap warning in submit reply"
    );

    // Validator requests changes on NX-0001, then author pushes a new commit to PR #10 -> re-enters SUBMITTED.
    inbox.comments.lock().unwrap().push(
        json!({"id": 3, "user": {"login": "carol", "type": "User"}, "body": format!("/fm vote NX-0001 fail {} https://example.org/log", "a".repeat(40)), "created_at": "2026-01-01T00:06:00Z", "issue_url": "https://api.github.com/repos/o/r/issues/1"}),
    );
    run(
        &inbox,
        &work,
        &policy,
        &tasks,
        true,
        start + Duration::minutes(8),
    )
    .unwrap();
    let state_cr: Value = serde_json::from_str(&git(
        &tmp.path().join("remote.git"),
        &["show", "forgemesh-state:state.json"],
    ))
    .unwrap();
    assert_eq!(state_cr["tasks"]["NX-0001"]["status"], "CHANGES_REQUESTED");

    inbox.prs.lock().unwrap().get_mut(&10).unwrap()["head"]["sha"] = json!("c".repeat(40));
    run(
        &inbox,
        &work,
        &policy,
        &tasks,
        false,
        start + Duration::minutes(10),
    )
    .unwrap();
    let state: Value = serde_json::from_str(&git(
        &tmp.path().join("remote.git"),
        &["show", "forgemesh-state:state.json"],
    ))
    .unwrap();
    assert_eq!(state["tasks"]["NX-0001"]["status"], "SUBMITTED");
    assert_eq!(
        state["tasks"]["NX-0001"]["submission"]["files"],
        json!(["shared.md"])
    );
}
