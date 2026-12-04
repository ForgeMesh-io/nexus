//! NX-0005 load simulation: 200 simulated agents, 50 tasks, 10 concurrent coordinators
//! racing against a real bare Git remote (`forgemesh::coordinator::run`).

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use forgemesh::{
    coordinator::{Inbox, run},
    core::fold,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{Barrier, Mutex},
    time::Instant,
};

const AGENTS: usize = 200;
const TASKS: usize = 50;
const COORDINATORS: usize = 10;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git invocation failed");
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8")
}

struct SimInbox {
    comments: Vec<Value>,
    replies: Mutex<Vec<String>>,
}

impl Inbox for SimInbox {
    fn comments_since(&self, since: Option<&str>) -> Result<Vec<Value>> {
        Ok(self
            .comments
            .iter()
            .filter(|c| since.is_none_or(|s| c["created_at"].as_str().unwrap() >= s))
            .cloned()
            .collect())
    }
    fn reply(&self, _: u64, body: &str) -> Result<()> {
        self.replies.lock().unwrap().push(body.to_owned());
        Ok(())
    }
    fn pull(&self, _: u64) -> Result<Option<Value>> {
        Ok(None)
    }
    fn files(&self, _: u64) -> Result<Vec<String>> {
        Ok(vec![])
    }
    fn diff(&self, _: u64) -> Result<String> {
        Ok(String::new())
    }
}

fn clone_worktree(dir: &Path, name: &str) -> PathBuf {
    git(dir, &["clone", "--quiet", "remote.git", name]);
    let work = dir.join(name);
    git(&work, &["config", "user.name", "Sim"]);
    git(&work, &["config", "user.email", "sim@example.test"]);
    work
}

fn main() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    git(root, &["init", "--quiet", "--bare", "remote.git"]);

    let start: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let policy = json!({"swarm": "bench", "max_active_claims_per_user": 1});
    let tasks: Vec<Value> = (1..=TASKS)
        .map(|i| {
            json!({
                "id": format!("BN-{i:04}"),
                "swarm": "bench",
                "title": format!("Benchmark task {i}"),
                "objective": "Synthetic claim contention target",
                "type": "developer",
                "priority": 1,
                "risk": "low"
            })
        })
        .collect();

    let comments: Vec<Value> = (0..AGENTS)
        .map(|i| {
            let task_idx = ((i * 37) % TASKS) + 1;
            let t = (start + Duration::seconds((i % 60) as i64))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
            json!({
                "id": (i + 1) as u64,
                "user": {"login": format!("agent-{i:03}"), "type": "User"},
                "body": format!("/fm claim BN-{task_idx:04}"),
                "created_at": t,
                "issue_url": "https://api.github.com/repos/o/r/issues/1",
                "html_url": "https://github.com/o/r/issues/1"
            })
        })
        .collect();

    let inbox = SimInbox {
        comments,
        replies: Mutex::default(),
    };
    let clones: Vec<PathBuf> = (0..COORDINATORS)
        .map(|i| clone_worktree(root, &format!("coord-{i}")))
        .collect();

    let t0 = Instant::now();
    let barrier = Barrier::new(COORDINATORS);
    let results: Vec<Value> = std::thread::scope(|s| {
        let handles: Vec<_> = clones
            .iter()
            .map(|work| {
                s.spawn(|| {
                    barrier.wait();
                    run(
                        &inbox,
                        work,
                        &policy,
                        &tasks,
                        false,
                        start + Duration::minutes(5),
                    )
                    .expect("coordinator run should recover from CAS conflicts")
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let elapsed = t0.elapsed();

    // Replay final remote journal and assert zero double claims.
    let lines = git(
        &root.join("remote.git"),
        &["show", "forgemesh-state:journal.jsonl"],
    );
    let events: Vec<Value> = lines
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let state = fold(&events, None)?;

    let claims: Vec<&Value> = state
        .decisions
        .iter()
        .filter(|d| d["kind"] == "claim")
        .collect();
    assert_eq!(claims.len(), AGENTS, "every claim comment evaluated once");

    let mut winners: BTreeMap<String, String> = BTreeMap::new();
    for d in &claims {
        if d["accepted"] == true {
            let tid = d["task"].as_str().unwrap().to_owned();
            let actor = d["actor"].as_str().unwrap().to_owned();
            if let Some(prev) = winners.insert(tid.clone(), actor.clone()) {
                panic!("DOUBLE CLAIM DETECTED on {tid}: {prev} vs {actor}");
            }
        }
    }
    assert_eq!(winners.len(), TASKS, "all 50 tasks should be claimed once");
    for (tid, actor) in &winners {
        assert_eq!(
            state.tasks[tid].claimant.as_deref(),
            Some(actor.as_str()),
            "state claimant mismatch for {tid}"
        );
    }

    let total_attempts: u64 = results
        .iter()
        .map(|r| r["attempts"].as_u64().unwrap_or(1))
        .sum();
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "agents": AGENTS,
            "tasks": TASKS,
            "coordinators": COORDINATORS,
            "wall_ms": elapsed.as_millis() as u64,
            "total_cas_attempts": total_attempts,
            "total_cas_retries": total_attempts.saturating_sub(COORDINATORS as u64),
            "claims_evaluated": claims.len(),
            "accepted_claims": winners.len(),
            "double_claims": 0,
            "machine": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "cpus": cpus
            }
        }))?
    );
    Ok(())
}
