//! Public dashboard projection derived from state/journal (`NX-0002`).

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use jsonschema::Validator;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

const DASHBOARD_SCHEMA: &str = include_str!("../forgemesh/schemas/dashboard.schema.json");

static VALIDATOR: LazyLock<Validator> = LazyLock::new(|| {
    let schema: Value =
        serde_json::from_str(DASHBOARD_SCHEMA).expect("dashboard schema is valid JSON");
    jsonschema::draft202012::new(&schema).expect("dashboard schema is valid")
});

pub fn summarize(snapshot: &Value, now: DateTime<Utc>) -> Result<Value> {
    let reference_time = snapshot["clock"]
        .as_str()
        .and_then(|s| s.parse::<DateTime<Utc>>().ok())
        .unwrap_or(now);

    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut participants: BTreeSet<String> = BTreeSet::new();
    let mut oldest: Option<DateTime<Utc>> = None;
    let mut oldest_raw: Option<String> = None;
    let mut validation_queue: u64 = 0;
    let mut needs_human = vec![];

    let empty_map = serde_json::Map::new();
    let tasks = snapshot["tasks"].as_object().unwrap_or(&empty_map);
    for (tid, task) in tasks {
        let status = task["display_status"]
            .as_str()
            .or_else(|| task["status"].as_str())
            .unwrap_or("AVAILABLE");
        *counts.entry(status.to_owned()).or_insert(0) += 1;

        if matches!(
            task["status"].as_str().unwrap_or(""),
            "CLAIMED"
                | "IN_PROGRESS"
                | "CHANGES_REQUESTED"
                | "SUBMITTED"
                | "VALIDATING"
                | "READY_TO_MERGE"
        ) && let Some(claimant) = task["claimant"].as_str()
        {
            participants.insert(claimant.to_ascii_lowercase());
        }

        let sub = &task["submission"];
        let pr = sub["pr"].as_u64();
        let actor = task["claimant"]
            .as_str()
            .or_else(|| sub["author"].as_str())
            .map(str::to_owned);

        if matches!(status, "SUBMITTED" | "VALIDATING") {
            validation_queue += 1;
            if let Some(at_str) = sub["at"].as_str()
                && let Ok(at) = at_str.parse::<DateTime<Utc>>()
                && oldest.is_none_or(|prev| at < prev)
            {
                oldest = Some(at);
                oldest_raw = Some(at_str.to_owned());
            }
        }

        let reason = match status {
            "READY_TO_MERGE" => Some("ready for maintainer merge decision"),
            "CHANGES_REQUESTED" => Some("changes requested by validator"),
            "BLOCKED" if task["block_reason"].is_string() => Some("explicitly blocked"),
            "SUBMITTED" | "VALIDATING"
                if sub["violations"].as_array().is_some_and(|v| !v.is_empty()) =>
            {
                Some("touches protected paths; maintainer approval required")
            }
            _ => None,
        };
        if let Some(reason) = reason {
            needs_human.push(json!({
                "task_id": tid,
                "status": status,
                "reason": reason,
                "actor": actor,
                "pr": pr,
            }));
        }
    }

    let age_seconds = oldest.map(|t| (reference_time - t).num_seconds().max(0));
    let out = json!({
        "version": 1,
        "clock": snapshot["clock"],
        "paused": snapshot["paused"] == true,
        "total_tasks": tasks.len(),
        "counts": counts,
        "active_participants": participants.len(),
        "validation_queue": validation_queue,
        "oldest_submission": oldest_raw,
        "validation_queue_age_seconds": age_seconds,
        "needs_human_decision": needs_human,
    });

    if let Err(err) = VALIDATOR.validate(&out) {
        bail!(
            "dashboard schema violation at {}: {err}",
            err.instance_path()
        );
    }
    Ok(out)
}
