use chrono::{Duration, Utc};
use forgemesh::{
    config,
    core::fold,
    evidence::{
        EvidenceStore, decide_observation, prune_or_withdraw, query_evidence, record_observation,
    },
    planner::{
        BatchDecision, DriftStore, MissionProposal, apply_batch, apply_batch_with_state,
        check_drift, check_drift_with_store, propose_from_issue, propose_from_issue_with_state,
    },
};
use serde_json::json;
use std::{fs, path::Path, process::Command};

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

fn setup_repo() -> (tempfile::TempDir, String) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init", "--quiet"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "user.email", "test@example.com"]);
    fs::create_dir_all(root.join(".forgemesh/tasks")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("README.md"), "# Demo repo\n").unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub fn greet() -> &'static str { \"hi\" }\n",
    )
    .unwrap();
    fs::write(
        root.join(".forgemesh/policy.json"),
        serde_json::to_string_pretty(&json!({
            "swarm": "demo",
            "maintainers": ["boss"],
            "lease_hours": 24
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        root.join(".forgemesh/tasks/DM-0001.json"),
        serde_json::to_string_pretty(&json!({
            "id": "DM-0001",
            "swarm": "demo",
            "title": "Initial docs check",
            "objective": "Verify README examples stay accurate",
            "type": "documentation",
            "priority": 1,
            "risk": "low",
            "files": ["README.md"],
            "acceptance": ["Verify README"],
            "execution": "none"
        }))
        .unwrap(),
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "--quiet", "-m", "initial"]);
    let sha = git(root, &["rev-parse", "HEAD"]);
    (tmp, sha)
}

#[test]
fn evidence_review_cannot_be_reused_after_the_outcome_changes() {
    let (tmp, sha) = setup_repo();
    let root = tmp.path();
    let now = Utc::now();
    let mut store = EvidenceStore::new("demo");
    let record = record_observation(
        &mut store,
        Some(root),
        "obs-1",
        "Greeting remains unchanged",
        vec!["src/**".into()],
        &sha,
        vec!["src/lib.rs".into()],
        vec![],
        "alice",
        "manual read",
        "supported",
        "public",
        7,
        now,
    )
    .unwrap();
    decide_observation(
        &mut store,
        "obs-1",
        "accepted",
        "verified",
        "bob",
        &record.artifact_digest,
        None,
        now,
    )
    .unwrap();
    store.records[0].outcome = "refuted".into();
    let hits = query_evidence(&store, Some(root), Some(&sha), &[], false, "", now).unwrap();
    assert_eq!(hits[0].status, "unverified");
}

#[test]
fn evidence_enforces_independence_revision_staleness_acl_and_withdrawal() {
    let (tmp, sha1) = setup_repo();
    let root = tmp.path();
    let now = Utc::now();
    let store_path = root.join(".forgemesh/evidence.json");
    let mut store = EvidenceStore::load(&store_path, "demo").unwrap();

    let rec = record_observation(
        &mut store,
        Some(root),
        "obs-1",
        "src/lib.rs returns static greeting",
        vec!["src/**".into()],
        &sha1,
        vec!["src/lib.rs".into()],
        vec![],
        "alice",
        "cargo test",
        "supported",
        "public",
        30,
        now,
    )
    .unwrap();
    assert_eq!(rec.inputs.len(), 1);
    assert_eq!(rec.inputs[0].blob_sha256.len(), 64);

    let err = decide_observation(
        &mut store,
        "obs-1",
        "accepted",
        "looks good to me",
        "alice",
        &rec.artifact_digest,
        Some("DM-0001".into()),
        now,
    )
    .unwrap_err();
    assert!(err.to_string().contains("creator"));

    decide_observation(
        &mut store,
        "obs-1",
        "accepted",
        "verified verbatim on HEAD",
        "bob",
        &rec.artifact_digest,
        Some("DM-0001".into()),
        now,
    )
    .unwrap();

    // Private record with unreviewed finding.
    record_observation(
        &mut store,
        Some(root),
        "obs-priv",
        "README contains private note",
        vec!["README.md".into()],
        &sha1,
        vec!["README.md".into()],
        vec![],
        "alice",
        "manual read",
        "inconclusive",
        "private",
        7,
        now,
    )
    .unwrap();

    // Public query on matching commit & allowed path sees obs-1 as current and filters out private.
    let hits = query_evidence(
        &store,
        Some(root),
        Some(&sha1),
        &["src/**".into()],
        false,
        "greeting",
        now,
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].status, "current");

    // Scope outside src/** returns 0 hits for obs-1.
    let scoped_out = query_evidence(
        &store,
        Some(root),
        Some(&sha1),
        &["README.md".into()],
        false,
        "",
        now,
    )
    .unwrap();
    assert!(scoped_out.is_empty());

    // Private ACL enabled returns obs-priv as unreviewed.
    let with_private = query_evidence(
        &store,
        Some(root),
        Some(&sha1),
        &["README.md".into()],
        true,
        "",
        now,
    )
    .unwrap();
    assert_eq!(with_private.len(), 1);
    assert_eq!(with_private[0].record.id, "obs-priv");
    assert_eq!(with_private[0].status, "unreviewed");

    // Touch an unrelated file on a new commit -> obs-1 becomes previously_observed (blob unchanged).
    fs::write(root.join("README.md"), "# Updated README\n").unwrap();
    git(root, &["add", "README.md"]);
    git(root, &["commit", "--quiet", "-m", "docs"]);
    let sha2 = git(root, &["rev-parse", "HEAD"]);

    let prev = query_evidence(
        &store,
        Some(root),
        Some(&sha2),
        &["src/**".into()],
        false,
        "",
        now,
    )
    .unwrap();
    assert_eq!(prev.len(), 1);
    assert_eq!(prev[0].status, "previously_observed");

    // Touch src/lib.rs -> obs-1 becomes stale because input blob digest changed.
    fs::write(
        root.join("src/lib.rs"),
        "pub fn greet() -> &'static str { \"hello\" }\n",
    )
    .unwrap();
    git(root, &["add", "src/lib.rs"]);
    git(root, &["commit", "--quiet", "-m", "code change"]);
    let sha3 = git(root, &["rev-parse", "HEAD"]);

    let stale = query_evidence(
        &store,
        Some(root),
        Some(&sha3),
        &["src/**".into()],
        false,
        "",
        now,
    )
    .unwrap();
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].status, "stale");
    assert!(!stale[0].gaps.is_empty());

    // Save/load roundtrip + withdrawal tombstone + retention expiry pruning.
    store.save(&store_path).unwrap();
    let mut reloaded = EvidenceStore::load(&store_path, "demo").unwrap();
    let pruned = prune_or_withdraw(&mut reloaded, Some("obs-1"), now + Duration::days(10));
    assert_eq!(pruned["removed"].as_array().unwrap().len(), 2); // obs-1 withdrawn + obs-priv expired after 10 > 7 days
    assert_eq!(reloaded.records.len(), 0);
    assert_eq!(reloaded.tombstones.len(), 2);
}

#[test]
fn planner_proposes_bounded_drafts_validates_batch_and_detects_drift() {
    let (tmp, sha1) = setup_repo();
    let root = tmp.path();
    let now = Utc::now();

    let draft = propose_from_issue(
        root,
        42,
        "Fix greeting typo in src/lib.rs",
        "Check src/lib.rs and README.md formatting.",
        &sha1,
        &["src/lib.rs".into(), "README.md".into()],
        None,
        5,
    )
    .unwrap();
    assert_eq!(draft["drafts_only"], true);
    let proposals: Vec<MissionProposal> =
        serde_json::from_value(draft["proposals"].clone()).unwrap();
    assert!(!proposals.is_empty() && proposals.len() <= 3);
    // Proposal generation never writes task files before maintainer batch approval.
    assert!(!root.join(".forgemesh/tasks/DM-0002.json").exists());

    // Batch apply admits editable proposals and passes check-config.
    let decision = BatchDecision {
        accept: vec![proposals[0].clone()],
        dismiss: proposals.iter().skip(1).map(|p| p.id.clone()).collect(),
    };
    let applied = apply_batch(root, &decision).unwrap();
    assert_eq!(applied["admitted"], json!(["DM-0002"]));
    assert!(root.join(".forgemesh/tasks/DM-0002.json").exists());
    let (_, tasks) = config::load(root).unwrap();
    assert_eq!(tasks.len(), 2);

    // Invalid proposal inside a batch triggers rollback without partial task writes.
    let mut bad = proposals[0].clone();
    bad.id = "DM-0003".into();
    bad.swarm = "wrong-swarm".into();
    assert!(
        apply_batch(
            root,
            &BatchDecision {
                accept: vec![bad],
                dismiss: vec![],
            },
        )
        .is_err()
    );
    assert!(!root.join(".forgemesh/tasks/DM-0003.json").exists());

    // Record reviewed evidence on src/lib.rs at sha1, then modify src/lib.rs -> check_drift emits a suggestion unless queue_full.
    let mut store = EvidenceStore::load(&root.join(".forgemesh/evidence.json"), "demo").unwrap();
    let rec = record_observation(
        &mut store,
        Some(root),
        "obs-drift",
        "Greeting verified",
        vec!["src/lib.rs".into()],
        &sha1,
        vec!["src/lib.rs".into()],
        vec![],
        "alice",
        "cargo test",
        "supported",
        "public",
        30,
        now,
    )
    .unwrap();
    decide_observation(
        &mut store,
        "obs-drift",
        "accepted",
        "checked",
        "bob",
        &rec.artifact_digest,
        Some("DM-0001".into()),
        now,
    )
    .unwrap();

    fs::write(
        root.join("src/lib.rs"),
        "pub fn greet() -> &'static str { \"bonjour\" }\n",
    )
    .unwrap();
    git(root, &["add", "src/lib.rs"]);
    git(root, &["commit", "--quiet", "-m", "change lib"]);
    let sha2 = git(root, &["rev-parse", "HEAD"]);

    let suppressed = check_drift(root, &store, &sha1, &sha2, &[], true).unwrap();
    assert_eq!(suppressed["suggestions"], json!([]));

    let drift = check_drift(root, &store, &sha1, &sha2, &[], false).unwrap();
    let suggestions = drift["suggestions"].as_array().unwrap();
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0]["evidence_id"], "obs-drift");
    assert_eq!(suggestions[0]["changed_paths"], json!(["src/lib.rs"]));

    let mut withdrawn = DriftStore::load(&root.join("drift.json")).unwrap();
    check_drift_with_store(root, &store, &mut withdrawn, &sha1, &sha2, None, false).unwrap();
    let mut after_withdrawal = store.clone();
    prune_or_withdraw(&mut after_withdrawal, Some("obs-drift"), now);
    let unchanged = check_drift_with_store(
        root,
        &after_withdrawal,
        &mut withdrawn,
        &sha2,
        &sha2,
        None,
        false,
    )
    .unwrap();
    assert_eq!(unchanged["pending_count"], 0);
    assert!(withdrawn.pending.is_empty());

    // Dismissing the evidence_id suppresses re-emission.
    let ev_id = suggestions[0]["evidence_id"].as_str().unwrap().to_owned();
    let dismissed = check_drift(root, &store, &sha1, &sha2, &[ev_id], false).unwrap();
    assert_eq!(dismissed["suggestions"], json!([]));

    // #1 must still propose even when task DM-0002 references #42 (or #10), not collide on prefix.
    let no_prefix_collision = propose_from_issue(
        root,
        4,
        "Short title",
        "Check README.md",
        &sha2,
        &["README.md".into()],
        None,
        3,
    )
    .unwrap();
    assert!(
        !no_prefix_collision["proposals"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Rejected observations never surface as current; disputed accepted observations trigger disputed status.
    let rej = record_observation(
        &mut store,
        Some(root),
        "obs-rej",
        "Claim was wrong",
        vec!["README.md".into()],
        &sha2,
        vec!["README.md".into()],
        vec![],
        "Alice",
        "manual",
        "refuted",
        "public",
        30,
        now,
    )
    .unwrap();
    assert!(
        decide_observation(
            &mut store,
            "obs-rej",
            "rejected",
            "self-check blocked",
            "alice",
            &rej.artifact_digest,
            None,
            now,
        )
        .is_err()
    );
    decide_observation(
        &mut store,
        "obs-rej",
        "rejected",
        "does not reproduce",
        "bob",
        &rej.artifact_digest,
        None,
        now,
    )
    .unwrap();
    let hits = query_evidence(
        &store,
        Some(root),
        Some(&sha2),
        &["README.md".into()],
        false,
        "",
        now,
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].status, "rejected");

    // Glob dependent_paths (`src/**`) trigger drift cleanly.
    let dep_rec = record_observation(
        &mut store,
        Some(root),
        "obs-dep-glob",
        "README mirrors src/lib.rs",
        vec!["README.md".into()],
        &sha1,
        vec!["README.md".into()],
        vec!["src/**".into()],
        "carol",
        "manual",
        "supported",
        "public",
        30,
        now,
    )
    .unwrap();
    decide_observation(
        &mut store,
        "obs-dep-glob",
        "accepted",
        "verified",
        "dave",
        &dep_rec.artifact_digest,
        None,
        now,
    )
    .unwrap();
    let dep_drift = check_drift(root, &store, &sha1, &sha2, &[], false).unwrap();
    assert!(
        dep_drift["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["evidence_id"] == "obs-dep-glob")
    );

    // Non-64-hex digests and no-repo observations stay `unverified` even when accepted,
    // and contextless queries return `historical`, never `current`.
    let mut unverified_store = EvidenceStore::new("demo");
    let bad_obs = record_observation(
        &mut unverified_store,
        None,
        "obs-bad",
        "Claim without repo or valid blob digest",
        vec!["src/lib.rs".into()],
        &"deadbeef".repeat(5),
        vec!["src/lib.rs".into()],
        vec![],
        "alice",
        "manual",
        "supported",
        "public",
        30,
        now,
    )
    .unwrap();
    decide_observation(
        &mut unverified_store,
        "obs-bad",
        "accepted",
        "verified",
        "bob",
        &bad_obs.artifact_digest,
        None,
        now,
    )
    .unwrap();
    let bad_hits = query_evidence(
        &unverified_store,
        Some(root),
        Some(&sha1),
        &[],
        false,
        "",
        now,
    )
    .unwrap();
    assert_eq!(bad_hits[0].status, "unverified");
    let no_context_hits = query_evidence(&store, None, None, &[], false, "README", now).unwrap();
    assert!(no_context_hits.iter().all(|h| h.status != "current"));
    assert!(
        no_context_hits
            .iter()
            .any(|h| h.record.id == "obs-dep-glob" && h.status == "historical")
    );

    // Prior verified evidence (`obs-dep-glob` at `sha1`) is reused when proposing on a new issue.
    let reused = propose_from_issue_with_state(
        root,
        77,
        "Update README after library check",
        "Ensure README aligns with src/lib.rs",
        &sha1,
        &["README.md".into()],
        Some(&store),
        None,
        3,
    )
    .unwrap();
    assert!(
        reused["reused_evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "obs-dep-glob"),
        "prior accepted evidence at matching commit should be cited as reused_evidence"
    );
    assert!(
        reused["proposals"][0]["evidence_for_doing_it"]
            .as_str()
            .unwrap_or("")
            .contains("obs-dep-glob")
    );

    // DriftStore tracks pending + dismissed items persistently and stops on saturated review queue.
    let drift_path = root.join(".forgemesh/drift.json");
    let mut drift_store = DriftStore::load(&drift_path).unwrap();
    let d1 =
        check_drift_with_store(root, &store, &mut drift_store, &sha1, &sha2, None, false).unwrap();
    assert_eq!(d1["pending_count"].as_u64().unwrap(), 2);
    drift_store.save(&drift_path).unwrap();
    let mut reloaded = DriftStore::load(&drift_path).unwrap();
    reloaded.dismiss("obs-drift");
    reloaded.dismiss("obs-dep-glob");
    let d2 =
        check_drift_with_store(root, &store, &mut reloaded, &sha1, &sha2, None, false).unwrap();
    assert_eq!(d2["suggestions"].as_array().unwrap().len(), 0);
    assert_eq!(d2["pending_count"].as_u64().unwrap(), 0);
    assert_eq!(d2["dismissed_count"].as_u64().unwrap(), 2);

    let ts_now = forgemesh::core::time(now);
    let full_state = fold(
        &[
            json!({"id": "e1", "time": ts_now, "kind": "policy", "actor": "@system", "policy": {"swarm": "demo", "validation_pressure": {"high_queue": 1}}}),
            json!({"id": "e2", "time": ts_now, "kind": "task", "actor": "@system", "task": {
                "id": "DM-0099", "swarm": "demo", "title": "Queued", "objective": "Busy", "type": "research", "priority": 1, "risk": "low", "files": ["src/other.rs"]
            }}),
            json!({"id": "e3", "time": ts_now, "kind": "claim", "actor": "alice", "task": "DM-0099"}),
            json!({"id": "e4", "time": ts_now, "kind": "submit", "actor": "alice", "task": "DM-0099", "submission": {"pr": 99, "head_sha": sha1, "author": "alice"}}),
        ],
        Some(now),
    )
    .unwrap();
    let mut dstore_sat = DriftStore::default();
    let d3 = check_drift_with_store(
        root,
        &store,
        &mut dstore_sat,
        &sha1,
        &sha2,
        Some(&full_state),
        false,
    )
    .unwrap();
    assert_eq!(d3["suggestions"], json!([]));
    assert!(
        d3["reason"]
            .as_str()
            .unwrap()
            .contains("review queue saturated")
    );
}

#[test]
fn github_planning_rejects_an_origin_from_a_different_repository() {
    let (tmp, _) = setup_repo();
    let root = tmp.path();
    git(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/demo.git",
        ],
    );
    forgemesh::planner::check_github_origin(root, "Acme/Demo").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_forgemesh"))
        .current_dir(root)
        .args([
            "plan",
            "propose-issue",
            "--issue",
            "42",
            "--fetch-issue",
            "--repo",
            "acme/other",
            "--base-ref",
            "HEAD",
            "--path",
            "README.md",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("origin does not match"));
    assert!(!root.join(".forgemesh/tasks/DM-0002.json").exists());
}

#[test]
fn intake_does_not_reuse_task_ids_from_the_authoritative_journal() {
    let (tmp, sha) = setup_repo();
    let root = tmp.path();
    let at = "2026-01-01T00:00:00Z";
    let mut previous = config::load(root).unwrap().1.remove(0);
    previous["id"] = json!("DM-0009");
    let live = fold(&[
        json!({"id":"p","kind":"policy","actor":"@system","time":at,"policy":{"swarm":"demo","maintainers":["boss"]}}),
        json!({"id":"t","kind":"task","actor":"@system","time":at,"task":previous}),
        json!({"id":"c","kind":"cancel","actor":"boss","time":at,"task":"DM-0009","reason":"retired"}),
    ], None).unwrap();
    let draft = propose_from_issue_with_state(
        root,
        42,
        "Check the guide",
        "",
        &sha,
        &["README.md".into()],
        None,
        Some(&live),
        1,
    )
    .unwrap();
    assert_eq!(draft["proposals"][0]["id"], "DM-0010");
    let mut mission: MissionProposal =
        serde_json::from_value(draft["proposals"][0].clone()).unwrap();
    mission.id = "DM-0009".into();
    let decision = BatchDecision {
        accept: vec![mission],
        dismiss: vec![],
    };
    assert!(apply_batch_with_state(root, &decision, Some(&live)).is_err());
    assert!(!root.join(".forgemesh/tasks/DM-0009.json").exists());
}

#[test]
fn incomplete_admission_is_hidden_until_recovered() {
    let (tmp, _) = setup_repo();
    let root = tmp.path();
    let mut first = config::load(root).unwrap().1.remove(0);
    first["id"] = json!("DM-0002");
    let mut second = first.clone();
    second["id"] = json!("DM-0003");
    let path = root.join(".forgemesh/tasks/DM-0002.json");
    let marker = root.join(".forgemesh/tasks/.admission-pending");
    let encode = |task: &serde_json::Value| serde_json::to_string_pretty(task).unwrap() + "\n";
    fs::write(&path, encode(&first)).unwrap();
    fs::write(&marker, json!([first, second]).to_string()).unwrap();

    assert!(config::load(root).is_err());
    let recover = || {
        Command::new(env!("CARGO_BIN_EXE_forgemesh"))
            .current_dir(root)
            .args(["plan", "recover"])
            .output()
            .unwrap()
    };

    fs::write(&path, "maintainer changes\n").unwrap();
    assert!(!recover().status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), "maintainer changes\n");
    assert!(marker.exists());

    fs::write(&path, encode(&first)).unwrap();
    git(root, &["add", ".forgemesh/tasks/DM-0002.json"]);
    assert!(!recover().status.success());
    assert!(path.exists());
    git(
        root,
        &["restore", "--staged", ".forgemesh/tasks/DM-0002.json"],
    );
    let recovered = recover();
    assert!(
        recovered.status.success(),
        "{}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    assert!(!path.exists());
    assert!(!marker.exists());
    assert_eq!(config::load(root).unwrap().1.len(), 1);
    assert!(recover().status.success());
}

#[test]
fn batch_admission_is_atomic_on_error_pause_and_stale_base() {
    let (tmp, sha1) = setup_repo();
    let root = tmp.path();

    let good = MissionProposal {
        id: "DM-0020".into(),
        swarm: "demo".into(),
        title: "Valid first draft".into(),
        objective: "Add docs safely".into(),
        question: "Does README need an update?".into(),
        evidence_for_doing_it: "Requested in issue #50".into(),
        kind: "documentation".into(),
        priority: 2,
        risk: "low".into(),
        files: vec!["README.md".into()],
        acceptance: vec!["Document README".into()],
        execution: "none".into(),
        base_ref: sha1.clone(),
        prerequisites: vec![],
    };
    let mut bad = good.clone();
    bad.id = "bad id with spaces".into();
    bad.files = vec!["src/other.rs".into()];

    let partial = BatchDecision {
        accept: vec![good.clone(), bad],
        dismiss: vec![],
    };
    assert!(apply_batch(root, &partial).is_err());
    assert!(
        !root.join(".forgemesh/tasks/DM-0020.json").exists(),
        "failed batch must leave disk clean without partial mission writes"
    );

    // Nonexistent base_ref rejects the batch cleanly.
    let mut stale = good.clone();
    stale.base_ref = "0".repeat(40);
    assert!(
        apply_batch(
            root,
            &BatchDecision {
                accept: vec![stale],
                dismiss: vec![],
            },
        )
        .is_err()
    );
    assert!(!root.join(".forgemesh/tasks/DM-0020.json").exists());

    let other_swarm = fold(
        &[json!({"id": "policy", "time": "2026-01-01T00:00:00Z", "kind": "policy", "actor": "@system", "policy": {"swarm": "other"}})],
        None,
    ).unwrap();
    let decision = BatchDecision {
        accept: vec![good.clone()],
        dismiss: vec![],
    };
    assert!(apply_batch_with_state(root, &decision, Some(&other_swarm)).is_err());
    assert!(!root.join(".forgemesh/tasks/DM-0020.json").exists());

    let source = forgemesh::planner::IssueSource {
        repository: "acme/demo".into(),
        number: 50,
        url: "https://github.com/acme/demo/issues/50".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
        base_ref: sha1.clone(),
        allowed_paths: vec!["README.md".into()],
    };
    source.check_missions(&decision.accept).unwrap();
    let mut widened = good.clone();
    widened.files.push("src/**".into());
    assert!(source.check_missions(&[widened]).is_err());

    // Git's default textual path quoting hides non-ASCII names from glob comparisons.
    let file = "src/café.rs";
    fs::write(root.join(file), "before\n").unwrap();
    git(root, &["add", "--", file]);
    git(root, &["commit", "--quiet", "-m", "Add non-ASCII path"]);
    let mut stale = good.clone();
    stale.files = vec![file.into()];
    assert!(
        apply_batch(
            root,
            &BatchDecision {
                accept: vec![stale],
                dismiss: vec![]
            }
        )
        .is_err()
    );
    assert!(!root.join(".forgemesh/tasks/DM-0020.json").exists());

    // Paused policy rejects applying an already-prepared valid batch.
    fs::write(
        root.join(".forgemesh/policy.json"),
        serde_json::to_string_pretty(&json!({
            "swarm": "demo",
            "maintainers": ["boss"],
            "paused": true,
            "protected_paths": [".forgemesh/policy.json", ".github/workflows/**"]
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(
        apply_batch_with_state(
            root,
            &BatchDecision {
                accept: vec![good],
                dismiss: vec![],
            },
            None,
        )
        .is_err()
    );
    assert!(!root.join(".forgemesh/tasks/DM-0020.json").exists());
}
