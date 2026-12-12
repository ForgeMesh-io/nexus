use crate::core::{State, Task};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
};

pub(crate) fn can_run(
    task: &Task,
    capabilities: &HashSet<String>,
    allowed: &HashSet<String>,
) -> bool {
    let mode = task.definition.execution.as_str();
    // Historical journals may predate the schema rule for read-only tasks.
    allowed.contains(mode)
        && (mode != "none"
            || task.raw["validation"]
                .get("commands")
                .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)))
        && task
            .definition
            .hardware
            .iter()
            .all(|tag| capabilities.contains(tag))
}

pub fn allowed_executions(capabilities: &HashSet<String>, explicit: &[String]) -> HashSet<String> {
    if !explicit.is_empty() {
        return explicit.iter().cloned().collect();
    }
    let mut allowed = HashSet::from(["none".to_owned()]);
    if capabilities.contains("tool:docker") || capabilities.contains("tool:podman") {
        allowed.insert("container".to_owned());
    }
    allowed
}

#[cfg(test)]
pub fn recommend(state: &State, actor: &str, capabilities: &HashSet<String>, salt: &str) -> Value {
    let allowed = allowed_executions(capabilities, &[]);
    recommend_for(state, actor, capabilities, &allowed, salt)
}

pub fn recommend_for(
    state: &State,
    actor: &str,
    capabilities: &HashSet<String>,
    allowed_executions: &HashSet<String>,
    salt: &str,
) -> Value {
    recommend_eligible(state, actor, capabilities, allowed_executions, salt, |_| {
        true
    })
}

pub fn recommend_eligible(
    state: &State,
    actor: &str,
    capabilities: &HashSet<String>,
    allowed_executions: &HashSet<String>,
    salt: &str,
    eligible: impl Fn(&Task) -> bool,
) -> Value {
    let queue = state.validation_queue();
    let in_review = state.tasks.values().filter(|t| t.status.review()).count();
    if state.policy.paused {
        return json!({"mode": "paused", "validation_queue": queue, "in_review": in_review,
            "validate": [], "validation_targets": {}, "claim": [], "paused": true, "tasks": {}});
    }
    let held: BTreeMap<_, _> = state
        .tasks
        .iter()
        .filter(|(_, t)| {
            t.status.leased()
                && t.claimant
                    .as_deref()
                    .is_some_and(|login| login.eq_ignore_ascii_case(actor))
        })
        .map(|(id, t)| {
            let mut spec = t.raw.clone();
            spec["status"] = json!(t.status);
            (id, spec)
        })
        .collect();
    if !held.is_empty() {
        return json!({"mode": "resume", "resume": held.keys().collect::<Vec<_>>(), "tasks": held,
            "claim": [], "validate": [], "paused": false, "validation_queue": queue, "in_review": in_review});
    }
    let matches = |task: &Task| eligible(task) && can_run(task, capabilities, allowed_executions);
    let policy = &state.policy;
    let pressure = &policy.validation_pressure;
    let share = if queue <= pressure.low_queue {
        pressure.dev_share_low
    } else if queue >= pressure.high_queue {
        pressure.dev_share_high
    } else {
        pressure.dev_share_mid
    };
    let digest = Sha256::digest(format!("{actor}|{salt}"));
    let bucket =
        f64::from(u32::from_be_bytes(digest[..4].try_into().unwrap())) / f64::from(u32::MAX);
    let mut validate = state
        .tasks
        .values()
        .filter(|t| {
            t.status.waiting()
                && !t.submission.is_null()
                && !t
                    .claimant
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(actor))
                && !t.submission["author"]
                    .as_str()
                    .is_some_and(|a| a.eq_ignore_ascii_case(actor))
                && !t.votes.keys().any(|v| v.eq_ignore_ascii_case(actor))
                && matches(t)
                && {
                    let needs = state.validation_needs(t);
                    needs.independent_passes > 0 || (needs.trusted_pass && state.trusted(actor))
                }
        })
        .collect::<Vec<_>>();
    validate.sort_by_key(|t| {
        (
            t.definition.priority,
            t.submission["at"].as_str().unwrap_or(""),
            &t.definition.id,
        )
    });
    let can_claim = !state.policy.paused
        && state.leased_count_for(actor) < state.policy.max_active_claims_per_user;
    let mut develop = if can_claim {
        state
            .tasks
            .values()
            .filter(|t| {
                state.display_status(t).claimable()
                    && state.conflicts(t).is_empty()
                    && matches(t)
                    && t.definition
                        .components
                        .iter()
                        .all(|c| state.component_load(c) < policy.wip_limit_per_component)
            })
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    let review_first = queue > 0 && bucket >= share;
    develop.sort_by_key(|t| {
        let d = &t.definition;
        let review = matches!(
            d.kind.as_str(),
            "reviewer" | "validator" | "challenger" | "integrator" | "benchmarker" | "security"
        );
        let unblocks = state
            .tasks
            .values()
            .filter(|other| other.definition.depends_on.contains(&d.id))
            .count();
        (
            !review_first || !review,
            d.priority,
            Reverse(unblocks),
            Reverse(d.hardware.len()),
            &d.id,
        )
    });
    // Back-pressure must not send a participant to an empty queue when they can still contribute.
    let mode = if !validate.is_empty() && (review_first || develop.is_empty()) {
        "validate"
    } else {
        "develop"
    };
    let validate = &validate[..validate.len().min(5)];
    let develop = &develop[..develop.len().min(5)];
    let ids = |tasks: &[&Task]| {
        tasks
            .iter()
            .map(|t| t.definition.id.clone())
            .collect::<Vec<_>>()
    };
    let validate_ids: HashSet<String> = validate.iter().map(|t| t.definition.id.clone()).collect();
    let tasks: BTreeMap<_, _> = validate
        .iter()
        .chain(develop)
        .map(|t| {
            let mut spec = t.raw.clone();
            spec["status"] = json!(state.display_status(t));
            if validate_ids.contains(&t.definition.id) && t.definition.execution == "none" {
                spec["review_instructions"] = json!(
                    "Read-only review (execution: \"none\"): check out or inspect the PR head commit SHA, verify all cited files, line references, and reproducible steps verbatim (plus `forgemesh check-config` if config changed), then post `/fm vote <ID> pass|fail <sha> <evidence-url>`. Do not run `forgemesh attest` (container-only)."
                );
            }
            (&t.definition.id, spec)
        })
        .collect();
    let validation_targets: BTreeMap<_, _> = validate
        .iter()
        .map(|t| {
            (
                &t.definition.id,
                json!({
                    "pr": t.submission["pr"],
                    "head_sha": t.submission["head_sha"],
                    "missing": state.validation_needs(t),
                }),
            )
        })
        .collect();
    json!({"mode": mode, "validation_queue": queue, "in_review": in_review,
        "validate": ids(validate), "validation_targets": validation_targets,
        "claim": ids(develop), "paused": policy.paused, "tasks": tasks})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{SYSTEM, fold};

    fn events(paused: Option<bool>) -> Vec<Value> {
        let policy = |paused| json!({"swarm": "nexus", "maintainers": ["boss"], "paused": paused});
        let mut events = vec![
            json!({"id": "e0", "kind": "policy", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM, "policy": policy(false)}),
            json!({"id": "e1", "kind": "task", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM,
                   "task": {"id": "NX-0001", "type": "developer", "priority": 1, "risk": "low"}}),
            json!({"id": "e2", "kind": "task", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM,
                   "task": {"id": "NX-0002", "type": "developer", "priority": 1, "risk": "low"}}),
            json!({"id": "e3", "kind": "claim", "time": "2026-01-01T00:10:00Z", "actor": "bob", "task": "NX-0002"}),
            json!({"id": "e4", "kind": "submit", "time": "2026-01-01T00:20:00Z", "actor": "bob", "task": "NX-0002",
                   "submission": {"pr": 2, "head_sha": "2".repeat(40), "author": "bob"}}),
        ];
        if let Some(paused) = paused {
            events.push(
                json!({"id": "e5", "kind": "policy", "time": "2026-01-02T00:00:00Z",
                               "actor": SYSTEM, "policy": policy(paused)}),
            );
        }
        events
    }

    #[test]
    fn reconnecting_actor_resumes_held_mission_before_taking_another() {
        let caps = HashSet::from(["tool:docker".to_owned()]);
        let state = fold(&events(None)[..4], None).unwrap();
        let rec = recommend(&state, "Bob", &caps, "2026-01-01");
        assert_eq!(rec["mode"], "resume");
        assert_eq!(rec["resume"], json!(["NX-0002"]));
        assert_eq!(rec["claim"], json!([]));
        assert_eq!(rec["validate"], json!([]));
        assert_eq!(rec["tasks"]["NX-0002"]["status"], "CLAIMED");
        let other = recommend(&state, "carol", &caps, "2026-01-01");
        assert_eq!(other["claim"], json!(["NX-0001"]));
    }

    #[test]
    fn pause_recommends_no_claim_or_validation() {
        let caps = HashSet::from(["tool:docker".to_owned()]);
        let state = fold(&events(Some(true)), None).unwrap();
        let rec = recommend(&state, "carol", &caps, "2026-01-01");
        assert_eq!(rec["mode"], "paused");
        assert_eq!(rec["paused"], true);
        assert!(rec["claim"].as_array().unwrap().is_empty());
        assert!(rec["validate"].as_array().unwrap().is_empty());
    }

    #[test]
    fn resume_recommends_again() {
        let caps = HashSet::from(["tool:docker".to_owned()]);
        let state = fold(&events(Some(false)), None).unwrap();
        let rec = recommend(&state, "carol", &caps, "2026-01-01");
        assert_eq!(rec["claim"], json!(["NX-0001"]));
        assert_eq!(rec["validate"], json!(["NX-0002"]));
    }

    #[test]
    fn case_variant_actor_cannot_validate_own_submission() {
        let caps = HashSet::from(["tool:docker".to_owned()]);
        let state = fold(&events(None), None).unwrap();
        let rec = recommend(&state, "Bob", &caps, "2026-01-01");
        assert_eq!(rec["validate"], json!([]));
    }

    #[test]
    fn without_docker_excludes_container_tasks_and_adds_none_review_instructions() {
        let policy = json!({"swarm": "nexus", "maintainers": ["boss"], "validation_pressure": {"dev_share_low": 0}});
        let evs = vec![
            json!({"id": "e0", "kind": "policy", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM, "policy": policy}),
            json!({"id": "e1", "kind": "task", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM,
                   "task": {"id": "NX-0001", "type": "developer", "priority": 0, "risk": "low", "execution": "container"}}),
            json!({"id": "e2", "kind": "task", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM,
                   "task": {"id": "NX-0002", "type": "documentation", "priority": 2, "risk": "low", "execution": "none"}}),
            json!({"id": "e3", "kind": "task", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM,
                   "task": {"id": "NX-0003", "type": "developer", "priority": 0, "risk": "low", "execution": "container"}}),
            json!({"id": "e4", "kind": "task", "time": "2026-01-01T00:00:00Z", "actor": SYSTEM,
                   "task": {"id": "NX-0004", "type": "documentation", "priority": 2, "risk": "low", "execution": "none"}}),
            json!({"id": "e5", "kind": "claim", "time": "2026-01-01T00:10:00Z", "actor": "alice", "task": "NX-0003"}),
            json!({"id": "e6", "kind": "submit", "time": "2026-01-01T00:20:00Z", "actor": "alice", "task": "NX-0003",
                   "submission": {"pr": 3, "head_sha": "3".repeat(40), "author": "alice"}}),
            json!({"id": "e7", "kind": "claim", "time": "2026-01-01T00:11:00Z", "actor": "bob", "task": "NX-0004"}),
            json!({"id": "e8", "kind": "submit", "time": "2026-01-01T00:21:00Z", "actor": "bob", "task": "NX-0004",
                   "submission": {"pr": 4, "head_sha": "4".repeat(40), "author": "bob"}}),
        ];
        let state = fold(&evs, None).unwrap();
        let no_docker = recommend(&state, "carol", &HashSet::new(), "2026-01-01");
        assert_eq!(no_docker["claim"], json!(["NX-0002"]));
        assert_eq!(no_docker["validate"], json!(["NX-0004"]));
        assert!(
            no_docker["tasks"]["NX-0004"]["review_instructions"]
                .as_str()
                .unwrap()
                .contains("Read-only review")
        );
    }
}
