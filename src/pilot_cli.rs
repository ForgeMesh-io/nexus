//! Local operator dispatcher for the bounded SQLite pilot ledger.
//!
//! Reads a JSON payload from stdin (up to 64 KiB, duplicate keys rejected)
//! matching the Python `pilot_cli.py` contract, plus `resolve-clock` and `queue`.

use crate::{
    pilot::{Pilot, PilotError, PilotResult, canonical_json},
    pilot_github::{GitHubPublisher, GitHubReader, UreqTransport},
    pilot_http::has_duplicate_json_keys,
    pilot_patch::check_patch,
};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

fn str_field<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> PilotResult<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| PilotError::new("invalid_input"))
}

fn opt_str_field<'a>(
    obj: &'a serde_json::Map<String, Value>,
    key: &str,
) -> PilotResult<Option<&'a str>> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        _ => Err(PilotError::new("invalid_input")),
    }
}

fn int_field(obj: &serde_json::Map<String, Value>, key: &str) -> PilotResult<i64> {
    obj.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| PilotError::new("invalid_input"))
}

fn opt_int_field(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    default: i64,
) -> PilotResult<i64> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_i64().ok_or_else(|| PilotError::new("invalid_input")),
    }
}

fn str_vec_field(obj: &serde_json::Map<String, Value>, key: &str) -> PilotResult<Vec<String>> {
    match obj.get(key) {
        None => Ok(vec![]),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| PilotError::new("invalid_input"))
            })
            .collect(),
        _ => Err(PilotError::new("invalid_input")),
    }
}

fn ensure_only_keys(obj: &serde_json::Map<String, Value>, allowed: &[&str]) -> PilotResult<()> {
    if obj.keys().all(|k| allowed.contains(&k.as_str())) {
        Ok(())
    } else {
        Err(PilotError::new("invalid_input"))
    }
}

pub fn publish_local(
    ledger: &Pilot,
    token: &str,
    task: &str,
    current_base: &str,
    destination: &str,
) -> PilotResult<i64> {
    let dir = Path::new(destination);
    if !dir.is_dir() {
        return Err(PilotError::new("invalid_destination"));
    }
    let payload = match ledger.dispatched(token, task)? {
        Some(existing) => existing,
        None => {
            let Some(fresh) = ledger.begin_dispatch(token, task, current_base, None)? else {
                return Err(PilotError::new("no_dispatch"));
            };
            let marker = fresh["marker"]
                .as_str()
                .ok_or_else(|| PilotError::new("storage_unavailable"))?;
            let target = dir.join(format!("{marker}.json"));
            let staged = dir.join(format!(".{marker}.tmp"));
            {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&staged)
                    .map_err(|_| PilotError::new("uncertain_dispatch"))?;
                file.write_all(canonical_json(&fresh).as_bytes())
                    .map_err(|_| PilotError::new("uncertain_dispatch"))?;
                file.sync_all()
                    .map_err(|_| PilotError::new("uncertain_dispatch"))?;
            }
            if fs::hard_link(&staged, &target).is_err() {
                let _ = fs::remove_file(&staged);
                return Err(PilotError::new("uncertain_dispatch"));
            }
            let _ = fs::remove_file(&staged);
            fresh
        }
    };
    let marker = payload["marker"]
        .as_str()
        .ok_or_else(|| PilotError::new("storage_unavailable"))?;
    let target = dir.join(format!("{marker}.json"));
    let meta = fs::metadata(&target).map_err(|_| PilotError::new("uncertain_dispatch"))?;
    if !meta.is_file() || meta.len() > 65_536 {
        return Err(PilotError::new("uncertain_dispatch"));
    }
    let raw = fs::read(&target).map_err(|_| PilotError::new("uncertain_dispatch"))?;
    let observed: Value =
        serde_json::from_slice(&raw).map_err(|_| PilotError::new("uncertain_dispatch"))?;
    if canonical_json(&observed) != canonical_json(&payload) {
        return Err(PilotError::new("uncertain_dispatch"));
    }
    if let Ok(dir_file) = OpenOptions::new().read(true).open(dir) {
        let _ = dir_file.sync_all();
    }
    let issue = payload["issue"]
        .as_i64()
        .ok_or_else(|| PilotError::new("storage_unavailable"))?;
    ledger.record_publication(token, marker, issue)
}

pub fn execute_action(ledger: &Pilot, action: &str, raw_json: &[u8]) -> PilotResult<Value> {
    if raw_json.len() > 65_536 || has_duplicate_json_keys(raw_json) {
        return Err(PilotError::new("invalid_input"));
    }
    let parsed: Value =
        serde_json::from_slice(raw_json).map_err(|_| PilotError::new("invalid_input"))?;
    let Some(obj) = parsed.as_object() else {
        return Err(PilotError::new("invalid_input"));
    };
    match action {
        "initialize" => {
            ensure_only_keys(
                obj,
                &[
                    "repository",
                    "active_limit",
                    "lease_seconds",
                    "publication_limit",
                ],
            )?;
            ledger.initialize(
                str_field(obj, "repository")?,
                opt_int_field(obj, "active_limit", 2)?,
                opt_int_field(obj, "lease_seconds", 900)?,
                opt_int_field(obj, "publication_limit", 1)?,
            )?;
            Ok(Value::Null)
        }
        "enroll" => {
            ensure_only_keys(obj, &["actor", "owner", "role"])?;
            let token = ledger.enroll(
                str_field(obj, "actor")?,
                str_field(obj, "owner")?,
                str_field(obj, "role")?,
            )?;
            Ok(json!(token))
        }
        "add-task" => {
            ensure_only_keys(obj, &["task", "issue", "base", "title", "paths", "kind"])?;
            let paths = str_vec_field(obj, "paths")?;
            let kind = opt_str_field(obj, "kind")?.unwrap_or("report");
            ledger.add_task(
                str_field(obj, "task")?,
                int_field(obj, "issue")?,
                str_field(obj, "base")?,
                str_field(obj, "title")?,
                &paths,
                kind,
            )?;
            Ok(Value::Null)
        }
        "discover" => {
            ensure_only_keys(obj, &["token"])?;
            ledger.discover(str_field(obj, "token")?)
        }
        "claim" => {
            ensure_only_keys(obj, &["token", "task", "request_id"])?;
            let attempt = ledger.claim(
                str_field(obj, "token")?,
                str_field(obj, "task")?,
                opt_str_field(obj, "request_id")?,
            )?;
            Ok(json!(attempt))
        }
        "submit" => {
            ensure_only_keys(obj, &["token", "task", "lease", "report", "request_id"])?;
            let digest = ledger.submit(
                str_field(obj, "token")?,
                str_field(obj, "task")?,
                int_field(obj, "lease")?,
                str_field(obj, "report")?,
                opt_str_field(obj, "request_id")?,
            )?;
            Ok(json!(digest))
        }
        "review" => {
            ensure_only_keys(
                obj,
                &[
                    "token",
                    "task",
                    "digest",
                    "verdict",
                    "evidence",
                    "request_id",
                ],
            )?;
            let status = ledger.review(
                str_field(obj, "token")?,
                str_field(obj, "task")?,
                str_field(obj, "digest")?,
                str_field(obj, "verdict")?,
                str_field(obj, "evidence")?,
                opt_str_field(obj, "request_id")?,
            )?;
            Ok(json!(status))
        }
        "inspect-report" => {
            ensure_only_keys(obj, &["token", "task"])?;
            ledger.inspect_report(str_field(obj, "token")?, str_field(obj, "task")?)
        }
        "authorize" => {
            ensure_only_keys(obj, &["token", "task", "digest"])?;
            let marker = ledger.authorize(
                str_field(obj, "token")?,
                str_field(obj, "task")?,
                str_field(obj, "digest")?,
            )?;
            Ok(json!(marker))
        }
        "decline" => {
            ensure_only_keys(obj, &["token", "task", "digest"])?;
            ledger.decline(
                str_field(obj, "token")?,
                str_field(obj, "task")?,
                str_field(obj, "digest")?,
            )?;
            Ok(Value::Null)
        }
        "revoke" => {
            ensure_only_keys(obj, &["token", "actor"])?;
            ledger.revoke(str_field(obj, "token")?, str_field(obj, "actor")?)?;
            Ok(Value::Null)
        }
        "stop" => {
            ensure_only_keys(obj, &["token"])?;
            ledger.stop(str_field(obj, "token")?)?;
            Ok(Value::Null)
        }
        "audit" => {
            ensure_only_keys(obj, &[])?;
            Ok(Value::Array(ledger.audit()?))
        }
        "upgrade" => {
            ensure_only_keys(obj, &[])?;
            ledger.upgrade()?;
            Ok(Value::Null)
        }
        "release" => {
            ensure_only_keys(obj, &["token", "task"])?;
            ledger.release(str_field(obj, "token")?, str_field(obj, "task")?)?;
            Ok(Value::Null)
        }
        "backup" => {
            ensure_only_keys(obj, &["destination"])?;
            let dest = Path::new(str_field(obj, "destination")?);
            if !dest.is_absolute() {
                return Err(PilotError::new("invalid_input"));
            }
            ledger.backup_and_check(dest)
        }
        "restore" => {
            ensure_only_keys(obj, &["token", "source"])?;
            let src = Path::new(str_field(obj, "source")?);
            if !src.is_absolute() {
                return Err(PilotError::new("invalid_input"));
            }
            ledger.restore(str_field(obj, "token")?, src)
        }
        "resolve-clock" => {
            ensure_only_keys(obj, &["token"])?;
            ledger.resolve_clock(str_field(obj, "token")?)
        }
        "queue" => {
            ensure_only_keys(obj, &[])?;
            ledger.operator_queue()
        }
        "publish-local" => {
            ensure_only_keys(obj, &["token", "task", "current_base", "destination"])?;
            let receipt = publish_local(
                ledger,
                str_field(obj, "token")?,
                str_field(obj, "task")?,
                str_field(obj, "current_base")?,
                str_field(obj, "destination")?,
            )?;
            Ok(json!(receipt))
        }
        "publish-github" => {
            ensure_only_keys(obj, &["token", "task", "bot_user_id"])?;
            let gh_token = std::env::var("NEXUS_GITHUB_TOKEN")
                .ok()
                .filter(|t| !t.is_empty());
            if gh_token.is_none() {
                return Err(PilotError::new("invalid_github_token"));
            }
            let api = std::env::var("GITHUB_API_URL").ok();
            let transport = UreqTransport::new(gh_token, api.as_deref())?;
            let publisher = GitHubPublisher::new(&transport, int_field(obj, "bot_user_id")?)?;
            let receipt =
                publisher.publish(ledger, str_field(obj, "token")?, str_field(obj, "task")?)?;
            Ok(json!(receipt))
        }
        "check-patch" => {
            ensure_only_keys(obj, &["task", "repository"])?;
            let task = str_field(obj, "task")?;
            let repo = str_field(obj, "repository")?;
            let repo_path = Path::new(repo);
            if !repo_path.is_absolute() || !repo_path.is_dir() {
                return Err(PilotError::new("invalid_input"));
            }
            let pending = ledger.patch_to_check(task)?;
            let base = pending["base"]
                .as_str()
                .ok_or_else(|| PilotError::new("storage_unavailable"))?;
            let digest = pending["digest"]
                .as_str()
                .ok_or_else(|| PilotError::new("storage_unavailable"))?;
            let patch = pending["patch"]
                .as_str()
                .ok_or_else(|| PilotError::new("storage_unavailable"))?;
            let paths: Vec<String> = pending["paths"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            let result = check_patch(repo_path, base, &paths, patch)?;
            if result["ok"] == true {
                let files: Vec<String> = result["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                ledger.record_check(task, digest, Some(&files), None)?;
            } else {
                let reason = result["reason"].as_str().unwrap_or("does_not_apply");
                ledger.record_check(task, digest, None, Some(reason))?;
            }
            Ok(result)
        }
        "propose" => {
            ensure_only_keys(obj, &[])?;
            let gh_token = std::env::var("NEXUS_GITHUB_TOKEN")
                .ok()
                .filter(|t| !t.is_empty());
            let api = std::env::var("GITHUB_API_URL").ok();
            let transport = UreqTransport::new(gh_token, api.as_deref())?;
            GitHubReader::new(&transport).propose(ledger)
        }
        _ => Err(PilotError::new("unknown_action")),
    }
}
