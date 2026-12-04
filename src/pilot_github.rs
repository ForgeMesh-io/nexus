//! Bounded consent reader, read-only issue proposer, and idempotent GitHub publisher
//! for the private Nexus pilot.

use crate::pilot::{Pilot, PilotError, PilotResult, valid_paths, valid_sha1};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
    time::Duration,
};

pub const CONSENT_FILE: &str = ".github/nexus.json";
const MAX_SCAN: usize = 15;
const MAX_RESPONSE_BYTES: u64 = 2_097_152;

pub trait Transport {
    fn request(
        &self,
        path: &str,
        body: Option<&str>,
        missing_ok: bool,
    ) -> PilotResult<Option<Value>>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
    api_base: String,
    token: Option<String>,
}

impl UreqTransport {
    pub fn new(token: Option<String>, api_base: Option<&str>) -> PilotResult<Self> {
        static TOKEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\Aghs_[a-zA-Z0-9_.=-]{36,2048}\z").unwrap());
        if let Some(ref t) = token
            && !TOKEN.is_match(t)
        {
            return Err(PilotError::new("invalid_github_token"));
        }
        let base = api_base
            .unwrap_or("https://api.github.com")
            .trim_end_matches('/')
            .to_owned();
        let uri: ureq::http::Uri = base
            .parse()
            .map_err(|_| PilotError::new("invalid_publisher_configuration"))?;
        let local_test = uri.host() == Some("127.0.0.1") && uri.scheme_str() == Some("http");
        if uri.scheme_str() != Some("https") && !local_test {
            return Err(PilotError::new("invalid_publisher_configuration"));
        }
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .into();
        Ok(Self {
            agent,
            api_base: base,
            token,
        })
    }
}

impl Transport for UreqTransport {
    fn request(
        &self,
        path: &str,
        body: Option<&str>,
        missing_ok: bool,
    ) -> PilotResult<Option<Value>> {
        let error_code = if body.is_none() {
            "github_unavailable"
        } else {
            "uncertain_dispatch"
        };
        let url = format!("{}{path}", self.api_base);
        let response = if let Some(body_text) = body {
            let mut req = self
                .agent
                .post(&url)
                .header("Accept", "application/vnd.github+json")
                .header("Content-Type", "application/json")
                .header("User-Agent", "ForgeMesh-Nexus-Pilot")
                .header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(ref t) = self.token {
                req = req.header("Authorization", &format!("Bearer {t}"));
            }
            req.send_json(json!({"body": body_text}))
        } else {
            let mut req = self
                .agent
                .get(&url)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "ForgeMesh-Nexus-Pilot")
                .header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(ref t) = self.token {
                req = req.header("Authorization", &format!("Bearer {t}"));
            }
            req.call()
        };
        let mut response = response.map_err(|_| PilotError::new(error_code))?;
        let status = response.status();
        if missing_ok && status == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(PilotError::new(error_code));
        }
        let raw = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES + 1)
            .read_to_vec()
            .map_err(|_| PilotError::new(error_code))?;
        if raw.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(PilotError::new(error_code));
        }
        serde_json::from_slice(&raw)
            .map(Some)
            .map_err(|_| PilotError::new(error_code))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Consent {
    pub nexus: i64,
    pub issues: Vec<i64>,
    pub read: Vec<String>,
    #[serde(default)]
    pub patch: Vec<String>,
}

fn covers(scope: &str, path: &str) -> bool {
    scope == path || (scope.ends_with('/') && path.startswith_compat(scope))
}

trait StartsWithCompat {
    fn startswith_compat(&self, prefix: &str) -> bool;
}

impl StartsWithCompat for str {
    fn startswith_compat(&self, prefix: &str) -> bool {
        self.starts_with(prefix)
    }
}

pub fn parse_consent(raw: &[u8]) -> PilotResult<Consent> {
    let val: Value = serde_json::from_slice(raw).map_err(|_| PilotError::new("invalid_consent"))?;
    let Some(obj) = val.as_object() else {
        return Err(PilotError::new("invalid_consent"));
    };
    if !["nexus", "issues", "read"]
        .iter()
        .all(|k| obj.contains_key(*k))
        || !obj
            .keys()
            .all(|k| matches!(k.as_str(), "nexus" | "issues" | "read" | "patch"))
    {
        return Err(PilotError::new("invalid_consent"));
    }
    if obj.get("nexus").and_then(Value::as_i64) != Some(1) {
        return Err(PilotError::new("invalid_consent"));
    }
    let issues_arr = obj
        .get("issues")
        .and_then(Value::as_array)
        .ok_or_else(|| PilotError::new("invalid_consent"))?;
    if issues_arr.len() > 100 {
        return Err(PilotError::new("invalid_consent"));
    }
    let mut issues = vec![];
    let mut seen_issues = BTreeSet::new();
    for item in issues_arr {
        let Some(n) = item.as_i64() else {
            return Err(PilotError::new("invalid_consent"));
        };
        if !(1..=i64::from(i32::MAX)).contains(&n) || !seen_issues.insert(n) {
            return Err(PilotError::new("invalid_consent"));
        }
        issues.push(n);
    }
    let read = parse_string_list(obj.get("read"))?;
    let patch = match obj.get("patch") {
        Some(v) => parse_string_list(Some(v))?,
        None => vec![],
    };
    if !valid_paths(&read, 16) || !valid_paths(&patch, 16) {
        return Err(PilotError::new("invalid_consent"));
    }
    Ok(Consent {
        nexus: 1,
        issues,
        read,
        patch,
    })
}

fn parse_string_list(value: Option<&Value>) -> PilotResult<Vec<String>> {
    let arr = value
        .and_then(Value::as_array)
        .ok_or_else(|| PilotError::new("invalid_consent"))?;
    arr.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| PilotError::new("invalid_consent"))
        })
        .collect()
}

pub fn check_consent(
    consent: &Consent,
    issue: i64,
    paths: &[String],
    changed: &[String],
) -> PilotResult<()> {
    if !consent.issues.contains(&issue)
        || !paths
            .iter()
            .all(|path| consent.read.iter().any(|scope| covers(scope, path)))
        || !changed
            .iter()
            .all(|path| consent.patch.iter().any(|scope| covers(scope, path)))
    {
        return Err(PilotError::new("no_consent"));
    }
    Ok(())
}

pub struct GitHubReader<'a, T: Transport> {
    transport: &'a T,
}

impl<'a, T: Transport> GitHubReader<'a, T> {
    pub fn new(transport: &'a T) -> Self {
        Self { transport }
    }

    pub fn repository(&self, repository: &str) -> PilotResult<(String, String)> {
        let path = format!("/repos/{repository}");
        let repo = self
            .transport
            .request(&path, None, false)?
            .ok_or_else(|| PilotError::new("github_unavailable"))?;
        let Some(obj) = repo.as_object() else {
            return Err(PilotError::new("ineligible_repository"));
        };
        if obj.get("private") != Some(&Value::Bool(false))
            || !obj
                .get("full_name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.eq_ignore_ascii_case(repository))
        {
            return Err(PilotError::new("ineligible_repository"));
        }
        let Some(branch) = obj
            .get("default_branch")
            .and_then(Value::as_str)
            .filter(|b| !b.is_empty())
        else {
            return Err(PilotError::new("ineligible_repository"));
        };
        let encoded_branch: String = branch
            .bytes()
            .flat_map(|b| {
                if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                    vec![b as char]
                } else {
                    format!("%{b:02X}").chars().collect()
                }
            })
            .collect();
        let head = self
            .transport
            .request(&format!("{path}/commits/{encoded_branch}"), None, false)?
            .ok_or_else(|| PilotError::new("github_unavailable"))?;
        let sha = head
            .get("sha")
            .and_then(Value::as_str)
            .ok_or_else(|| PilotError::new("github_unavailable"))?;
        valid_sha1(sha).map_err(|_| PilotError::new("github_unavailable"))?;
        Ok((path, sha.to_owned()))
    }

    pub fn consent(&self, repo_path: &str, head: &str) -> PilotResult<Consent> {
        let file = self
            .transport
            .request(
                &format!("{repo_path}/contents/{CONSENT_FILE}?ref={head}"),
                None,
                true,
            )?
            .ok_or_else(|| PilotError::new("no_consent"))?;
        if file.get("type").and_then(Value::as_str) != Some("file")
            || file.get("encoding").and_then(Value::as_str) != Some("base64")
        {
            return Err(PilotError::new("invalid_consent"));
        }
        let cleaned: String = file
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .filter(|c| *c != '\n' && *c != '\r')
            .collect();
        let decoded = STANDARD
            .decode(cleaned)
            .map_err(|_| PilotError::new("invalid_consent"))?;
        if decoded.len() > 65_536 {
            return Err(PilotError::new("invalid_consent"));
        }
        parse_consent(&decoded)
    }

    pub fn human_work(&self, issue_path: &str) -> PilotResult<Option<&'static str>> {
        let mut linked: i64 = 0;
        for page in [1, 2] {
            let batch_val = self
                .transport
                .request(
                    &format!("{issue_path}/timeline?per_page=100&page={page}"),
                    None,
                    false,
                )?
                .ok_or_else(|| PilotError::new("github_unavailable"))?;
            let Some(batch) = batch_val.as_array() else {
                return Err(PilotError::new("github_unavailable"));
            };
            if batch.len() > 100 {
                return Err(PilotError::new("github_unavailable"));
            }
            for event in batch {
                let Some(kind) = event.get("event").and_then(Value::as_str) else {
                    return Err(PilotError::new("github_unavailable"));
                };
                match kind {
                    "connected" => linked += 1,
                    "disconnected" => linked -= 1,
                    "cross-referenced" => {
                        if let Some(other) = event.get("source").and_then(|s| s.get("issue"))
                            && other.get("pull_request").is_some()
                            && other.get("state").and_then(Value::as_str) == Some("open")
                        {
                            return Ok(Some("open_pull_request"));
                        }
                    }
                    _ => {}
                }
            }
            if batch.len() < 100 {
                return Ok(if linked > 0 {
                    Some("linked_pull_request")
                } else {
                    None
                });
            }
        }
        Ok(Some("timeline_too_long"))
    }

    pub fn propose(&self, ledger: &Pilot) -> PilotResult<Value> {
        let (repo, known) = ledger.task_issues()?;
        let (path, head) = self.repository(&repo)?;
        let consent = self.consent(&path, &head)?;
        let mut candidates = vec![];
        let mut skipped = BTreeMap::new();
        for &number in consent.issues.iter().take(MAX_SCAN) {
            if known.contains(&number) {
                skipped.insert(number.to_string(), "already_a_task".to_owned());
                continue;
            }
            let issue_opt =
                self.transport
                    .request(&format!("{path}/issues/{number}"), None, true)?;
            let reason = match issue_opt.as_ref().and_then(Value::as_object) {
                None => Some("unavailable"),
                Some(issue) if issue.get("number").and_then(Value::as_i64) != Some(number) => {
                    Some("unavailable")
                }
                Some(issue) if issue.contains_key("pull_request") => Some("pull_request"),
                Some(issue) if issue.get("state").and_then(Value::as_str) != Some("open") => {
                    Some("closed")
                }
                Some(issue) if issue.get("locked") == Some(&Value::Bool(true)) => Some("locked"),
                Some(issue)
                    if issue
                        .get("assignees")
                        .and_then(Value::as_array)
                        .is_some_and(|a| !a.is_empty())
                        || issue.get("assignee").is_some_and(|a| !a.is_null()) =>
                {
                    Some("assigned")
                }
                Some(_) => self.human_work(&format!("{path}/issues/{number}"))?,
            };
            if let Some(reason) = reason {
                skipped.insert(number.to_string(), reason.to_owned());
                continue;
            }
            let issue = issue_opt.unwrap();
            let raw_title = issue.get("title").and_then(Value::as_str).unwrap_or("");
            let cleaned: String = raw_title
                .replace('\0', "")
                .trim()
                .chars()
                .take(256)
                .collect();
            let title = if cleaned.is_empty() {
                format!("Issue {number}")
            } else {
                cleaned
            };
            let labels: Vec<String> = issue
                .get("labels")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|l| l.get("name").and_then(Value::as_str).map(str::to_owned))
                .collect();
            candidates.push(json!({
                "issue": number,
                "title": title,
                "labels": labels,
                "comments": issue.get("comments").and_then(Value::as_i64),
                "updated_at": issue.get("updated_at").and_then(Value::as_str),
                "add_task": {
                    "task": format!("issue-{number}"),
                    "issue": number,
                    "base": head,
                    "title": title,
                    "paths": consent.read,
                },
            }));
        }
        Ok(json!({
            "repository": repo,
            "base": head,
            "candidates": candidates,
            "skipped": skipped,
            "truncated": consent.issues.len() > MAX_SCAN,
        }))
    }
}

pub struct GitHubPublisher<'a, T: Transport> {
    reader: GitHubReader<'a, T>,
    bot_user_id: i64,
}

impl<'a, T: Transport> GitHubPublisher<'a, T> {
    pub fn new(transport: &'a T, bot_user_id: i64) -> PilotResult<Self> {
        if bot_user_id < 1 {
            return Err(PilotError::new("invalid_publisher_configuration"));
        }
        Ok(Self {
            reader: GitHubReader::new(transport),
            bot_user_id,
        })
    }

    pub fn format_body(intent: &Value) -> String {
        let report = intent["report"].as_str().unwrap_or("");
        let indented = report
            .lines()
            .map(|l| format!("    {l}"))
            .collect::<Vec<_>>()
            .join("\n");
        let base = intent["base"].as_str().unwrap_or("");
        let digest = intent["digest"].as_str().unwrap_or("");
        let marker = intent["marker"].as_str().unwrap_or("");
        let lead = if intent["kind"].as_str() == Some("patch") {
            format!(
                "Nexus patch for `{base}`, checked in a sandbox and reviewed. Patch SHA-256: `{digest}`. Apply it with `git apply` at that commit."
            )
        } else {
            format!("Nexus report for `{base}`. Report SHA-256: `{digest}`.")
        };
        format!("<!-- forgemesh-nexus:{marker} -->\n\n{lead}\n\n{indented}")
    }

    fn receipt(&self, comment: Option<&Value>, body: &str) -> Option<i64> {
        let c = comment?.as_object()?;
        if c.get("body").and_then(Value::as_str) != Some(body) {
            return None;
        }
        if c.get("user")
            .and_then(|u| u.get("id"))
            .and_then(Value::as_i64)
            != Some(self.bot_user_id)
        {
            return None;
        }
        c.get("id").and_then(Value::as_i64).filter(|&id| id >= 1)
    }

    pub fn publish(&self, ledger: &Pilot, token: &str, task: &str) -> PilotResult<i64> {
        if let Some(intent) = ledger.dispatched(token, task)? {
            return self.reconcile(ledger, token, &intent);
        }
        let Some(target) = ledger.pending_target(token, task)? else {
            return Err(PilotError::new("no_dispatch"));
        };
        let issue = target["issue"]
            .as_i64()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        let repo = target["repository"]
            .as_str()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        let (path, head) = self.reader.repository(repo)?;
        let path_issue = format!("{path}/issues/{issue}");
        let current = self
            .reader
            .transport
            .request(&path_issue, None, false)?
            .ok_or_else(|| PilotError::new("ineligible_issue"))?;
        let Some(curr_obj) = current.as_object() else {
            return Err(PilotError::new("ineligible_issue"));
        };
        if curr_obj.get("number").and_then(Value::as_i64) != Some(issue)
            || curr_obj.get("state").and_then(Value::as_str) != Some("open")
            || curr_obj.get("locked") == Some(&Value::Bool(true))
            || curr_obj.contains_key("pull_request")
        {
            return Err(PilotError::new("ineligible_issue"));
        }
        if curr_obj
            .get("assignees")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
            || curr_obj.get("assignee").is_some_and(|a| !a.is_null())
        {
            return Err(PilotError::new("assigned"));
        }
        let kind = target["kind"].as_str().unwrap_or("report");
        let checked: Vec<String> = target["checked"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        if kind == "patch" && checked.is_empty() {
            return Err(PilotError::new("not_checked"));
        }
        let paths: Vec<String> = target["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let consent = self.reader.consent(&path, &head)?;
        check_consent(&consent, issue, &paths, &checked)?;
        let target_base = target["base"].as_str().unwrap_or("");
        let base = if head == target_base || self.unchanged(&path, target_base, &paths, &head) {
            target_base
        } else {
            &head
        };
        if let Some(reason) = self.reader.human_work(&path_issue)? {
            return Err(PilotError::new(reason));
        }
        let Some(intent) = ledger.begin_dispatch(token, task, base, Some(&head))? else {
            return Err(PilotError::new("no_dispatch"));
        };
        let body = Self::format_body(&intent);
        let posted =
            self.reader
                .transport
                .request(&format!("{path_issue}/comments"), Some(&body), false)?;
        let Some(receipt) = self.receipt(posted.as_ref(), &body) else {
            return Err(PilotError::new("uncertain_dispatch"));
        };
        let marker = intent["marker"]
            .as_str()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        ledger.record_publication(token, marker, receipt)
    }

    fn unchanged(&self, path: &str, base: &str, paths: &[String], head: &str) -> bool {
        let Ok(Some(diff)) =
            self.reader
                .transport
                .request(&format!("{path}/compare/{base}...{head}"), None, false)
        else {
            return false;
        };
        let Some(files) = diff.get("files").and_then(Value::as_array) else {
            return false;
        };
        let total_commits = diff
            .get("total_commits")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if diff.get("status").and_then(Value::as_str) != Some("ahead")
            || files.len() >= 300
            || !(1..250).contains(&total_commits)
        {
            return false;
        }
        let scopes: Vec<&str> = if paths.is_empty() {
            vec![""]
        } else {
            paths.iter().map(String::as_str).collect()
        };
        for changed in files {
            let Some(obj) = changed.as_object() else {
                return false;
            };
            let Some(first) = obj.get("filename").and_then(Value::as_str) else {
                return false;
            };
            for name in [
                Some(first),
                obj.get("previous_filename").and_then(Value::as_str),
            ]
            .into_iter()
            .flatten()
            {
                if name != CONSENT_FILE
                    && scopes
                        .iter()
                        .any(|scope| scope.is_empty() || covers(scope, name))
                {
                    return false;
                }
            }
        }
        true
    }

    fn reconcile(&self, ledger: &Pilot, token: &str, intent: &Value) -> PilotResult<i64> {
        let repo = intent["repository"].as_str().unwrap_or("");
        let issue = intent["issue"].as_i64().unwrap_or(0);
        let path = format!("/repos/{repo}/issues/{issue}/comments");
        let body = Self::format_body(intent);
        let mut matches = vec![];
        let mut complete = false;
        for page in 1..=5 {
            let Some(comments_val) = self
                .reader
                .transport
                .request(&format!("{path}?per_page=100&page={page}"), None, false)
                .map_err(|_| PilotError::new("uncertain_dispatch"))?
            else {
                return Err(PilotError::new("uncertain_dispatch"));
            };
            let Some(comments) = comments_val.as_array() else {
                return Err(PilotError::new("uncertain_dispatch"));
            };
            if comments.len() > 100 {
                return Err(PilotError::new("uncertain_dispatch"));
            }
            for comment in comments {
                if let Some(receipt) = self.receipt(Some(comment), &body) {
                    matches.push(receipt);
                }
            }
            if comments.len() < 100 {
                complete = true;
                break;
            }
        }
        if !complete || matches.len() != 1 {
            return Err(PilotError::new("uncertain_dispatch"));
        }
        let marker = intent["marker"]
            .as_str()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        ledger.record_publication(token, marker, matches[0])
    }
}
