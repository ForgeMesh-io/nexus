//! Deterministic overlap detection across active submissions (`NX-0007`).

use crate::core::{State, glob_matches};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn pattern_overlap(a: &str, b: &str) -> bool {
    let prefix = |s: &str| s.find(['*', '?', '[']).unwrap_or(s.len());
    glob_matches(a, b)
        || glob_matches(b, a)
        || (prefix(a) < a.len() && b[..prefix(b)].starts_with(&a[..prefix(a)]))
        || (prefix(b) < b.len() && a[..prefix(a)].starts_with(&b[..prefix(b)]))
}

/// Detect overlapping active submissions deterministically without calling any model.
/// `changed_files` optionally maps a task ID or PR number string to concrete changed paths.
pub fn detect(state: &State, changed_files: &BTreeMap<String, Vec<String>>) -> Value {
    let mut active: Vec<(&String, &crate::core::Task)> = state
        .tasks
        .iter()
        .filter(|(_, t)| t.status.review() && !t.submission.is_null())
        .collect();
    active.sort_by_key(|(a, _)| *a);

    let mut pairs = vec![];
    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            let (id_a, task_a) = active[i];
            let (id_b, task_b) = active[j];
            let pr_a = task_a.submission["pr"].as_u64();
            let pr_b = task_b.submission["pr"].as_u64();

            let files_a = concrete_or_declared(
                id_a,
                pr_a,
                &task_a.submission["files"],
                task_a.definition.raw_files(),
                changed_files,
            );
            let files_b = concrete_or_declared(
                id_b,
                pr_b,
                &task_b.submission["files"],
                task_b.definition.raw_files(),
                changed_files,
            );

            let mut reasons = BTreeSet::new();
            for fa in &files_a {
                for fb in &files_b {
                    if pattern_overlap(fa, fb) {
                        reasons.insert(format!("{fa} <-> {fb}"));
                    }
                }
            }
            if !reasons.is_empty() {
                pairs.push(json!({
                    "task_a": id_a,
                    "pr_a": pr_a,
                    "task_b": id_b,
                    "pr_b": pr_b,
                    "overlaps": reasons.into_iter().collect::<Vec<_>>(),
                }));
            }
        }
    }

    json!({
        "active_submissions": active.len(),
        "conflicts": pairs,
    })
}

fn concrete_or_declared(
    task_id: &str,
    pr: Option<u64>,
    submitted_files: &Value,
    declared: &[String],
    changed_files: &BTreeMap<String, Vec<String>>,
) -> Vec<String> {
    if let Some(files) = changed_files.get(task_id) {
        return files.clone();
    }
    if let Some(pr_num) = pr {
        if let Some(files) = changed_files.get(&pr_num.to_string()) {
            return files.clone();
        }
        if let Some(files) = changed_files.get(&format!("#{pr_num}")) {
            return files.clone();
        }
    }
    if let Some(arr) = submitted_files.as_array() {
        let concrete: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        if !concrete.is_empty() {
            return concrete;
        }
    }
    declared.to_vec()
}
