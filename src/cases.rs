//! Static public case export for portal/clinic inspection (`17-WEBSITE-AND-IDENTITY.md`).

use crate::{
    core::{Clock, State},
    evidence::EvidenceStore,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub fn export_public_cases(
    state: &State,
    evidence: Option<&EvidenceStore>,
    case_id: &str,
    approved_digest: Option<&str>,
    now: Clock,
) -> Result<Value> {
    ensure!(
        evidence.is_none_or(|store| store.project_id == state.policy.swarm_name()),
        "case evidence belongs to a different project"
    );
    let task = state.tasks.get(case_id).context("unknown case")?;
    ensure!(
        !task.submission.is_null() || !task.attempts.is_empty(),
        "case has no recorded attempt"
    );
    if approved_digest.is_some() {
        ensure!(
            task.votes
                .values()
                .any(|vote| vote["sha"] == task.submission["head_sha"]),
            "case requires a recorded review of the exported revision"
        );
    }
    let case = case_snapshot(state, task, evidence, now);
    let mut snapshot = json!({"version": 1, "cases": [case]});
    let digest = crate::pilot::sha256_hex(&serde_json::to_vec(&snapshot)?);
    ensure!(
        approved_digest.is_none_or(|approved| approved == digest),
        "case digest changed since preview; review the new snapshot before approving it"
    );
    snapshot["sha256"] = json!(digest);
    snapshot["publication"] = json!(if approved_digest.is_some() {
        "approved"
    } else {
        "preview"
    });
    Ok(snapshot)
}

fn case_snapshot(
    state: &State,
    task: &crate::core::Task,
    evidence: Option<&EvidenceStore>,
    now: Clock,
) -> Value {
    let id = &task.definition.id;
    let status = state.display_status(task).to_string();
    let head_sha = task.submission["head_sha"].as_str().map(str::to_owned);
    let pr = task.submission["pr"].as_u64();
    let author = task.submission["author"].as_str().map(str::to_owned);
    let audit = task.submission["audit"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let votes: Vec<Value> = task
        .votes
        .iter()
        .map(|(voter, v)| {
            json!({
                "reviewer": voter,
                "verdict": v["verdict"],
                "sha": v["sha"],
                "evidence": v["evidence"],
                "at": v["at"],
            })
        })
        .collect();
    let related_evidence: Vec<Value> = evidence
        .map(|store| {
            store
                .records
                .iter()
                .filter(|rec| rec.applicability.visibility == "public")
                .filter(|rec| {
                    !store.tombstones.iter().any(|entry| entry.id == rec.id)
                        && rec.reviewed_as_accepted()
                        && rec.retained_at(now)
                })
                .filter(|rec| {
                    rec.decision
                        .as_ref()
                        .is_some_and(|d| d.issue_or_adr.as_deref() == Some(id.as_str()))
                        || head_sha
                            .as_deref()
                            .is_some_and(|sha| rec.applicability.latest_revision == sha)
                })
                .cloned()
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
                .collect()
        })
        .unwrap_or_default();

    json!({
        "id": id,
        "swarm": state.policy.swarm_name(),
        "title": task.raw["title"],
        "objective": task.raw["objective"],
        "status": status,
        "author": author,
        "pr": pr,
        "head_sha": head_sha,
        "votes": votes,
        "audit": audit,
        "attempts": task.attempts.len(),
        "evidence": related_evidence,
    })
}
