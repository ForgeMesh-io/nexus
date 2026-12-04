//! Project-level bounded mission planner (`08-SWARM-INTELLIGENCE.md`).
//!
//! Generates 0 to 3 editable mission proposals from one starting issue (without
//! reserving slots or auto-admitting), applies maintainer batch accept/edit/dismiss
//! decisions with `check-config` validation, and emits at most 3 proactive drift
//! suggestions when reviewed evidence inputs change.

use crate::{
    config,
    core::{State, text},
    evidence::{EvidenceStore, query_evidence},
};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Write},
    path::Path,
    process::Command,
    sync::LazyLock,
};

const MAX_PROPOSALS: usize = 3;

fn check_journal_swarm(state: Option<&State>, swarm: &str) -> Result<()> {
    ensure!(
        state.is_none_or(|s| s.policy.swarm_name() == swarm),
        "journal does not belong to swarm '{swarm}'"
    );
    Ok(())
}

pub fn resolve_commit(root: &Path, revision: &str) -> Result<String> {
    let result = Command::new("git")
        .current_dir(root)
        .args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ])
        .output()
        .context("resolving revision")?;
    ensure!(
        result.status.success(),
        "revision '{revision}' does not resolve in repository"
    );
    Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}

pub fn check_github_origin(root: &Path, repo: &str) -> Result<()> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["config", "--get", "remote.origin.url"])
        .output()
        .context("reading repository origin")?;
    ensure!(
        output.status.success(),
        "a GitHub origin is required for issue intake"
    );
    let origin = std::str::from_utf8(&output.stdout)?.trim();
    let repo_path = origin
        .strip_prefix("https://github.com/")
        .or_else(|| origin.strip_prefix("git@github.com:"))
        .or_else(|| origin.strip_prefix("ssh://git@github.com/"));
    ensure!(
        repo_path.is_some_and(|path| path
            .strip_suffix(".git")
            .unwrap_or(path)
            .eq_ignore_ascii_case(repo)),
        "origin does not match the selected GitHub repository"
    );
    Ok(())
}

pub(crate) fn changed_paths(root: &Path, from: &str, to: &str) -> Result<BTreeSet<String>> {
    let result = Command::new("git")
        .current_dir(root)
        .args(["diff", "--name-only", "--no-renames", "-z", from, to, "--"])
        .output()
        .context("reading changed paths")?;
    ensure!(result.status.success(), "could not diff {from}..{to}");
    // NUL delimiters preserve Git path bytes without quoting or trimming.
    Ok(String::from_utf8(result.stdout)
        .context("changed paths are not UTF-8")?
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct DriftStore {
    pub version: u32,
    #[serde(default)]
    pub pending: Vec<DriftSuggestion>,
    #[serde(default)]
    pub dismissed: Vec<String>,
}

impl DriftStore {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let store: Self = serde_json::from_slice(&bytes)
                    .with_context(|| format!("parsing {}", path.display()))?;
                ensure!(store.version == 1, "unsupported drift store version");
                Ok(store)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self {
                version: 1,
                pending: vec![],
                dismissed: vec![],
            }),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)? + "\n")
            .with_context(|| format!("writing {}", path.display()))
    }

    pub fn dismiss(&mut self, evidence_or_id: &str) {
        let evidence_id = self
            .pending
            .iter()
            .find(|suggestion| suggestion.id == evidence_or_id)
            .map_or_else(
                || evidence_or_id.to_owned(),
                |suggestion| suggestion.evidence_id.clone(),
            );
        self.pending.retain(|s| s.evidence_id != evidence_id);
        if !self.dismissed.contains(&evidence_id) {
            self.dismissed.push(evidence_id);
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MissionProposal {
    pub id: String,
    pub swarm: String,
    pub title: String,
    pub objective: String,
    pub question: String,
    pub evidence_for_doing_it: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub priority: u8,
    pub risk: String,
    pub files: Vec<String>,
    pub acceptance: Vec<String>,
    pub execution: String,
    pub base_ref: String,
    #[serde(default)]
    pub prerequisites: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BatchDecision {
    #[serde(default)]
    pub accept: Vec<MissionProposal>,
    #[serde(default)]
    pub dismiss: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct IssueSource {
    pub repository: String,
    pub number: u64,
    pub url: String,
    pub updated_at: String,
    pub base_ref: String,
    pub allowed_paths: Vec<String>,
}

impl IssueSource {
    pub fn check_paths(&self) -> Result<()> {
        ensure!(
            !self.allowed_paths.is_empty()
                && self
                    .allowed_paths
                    .iter()
                    .all(|path| crate::session::safe_repo_path(path)),
            "issue planning requires nonempty repository-relative allowed paths"
        );
        Ok(())
    }

    pub fn check_missions(&self, missions: &[MissionProposal]) -> Result<()> {
        self.check_paths()?;
        for proposal in missions {
            ensure!(
                proposal.base_ref == self.base_ref,
                "accepted missions must use the reviewed issue's base revision; regenerate the draft to change it"
            );
            ensure!(
                !proposal.files.is_empty()
                    && proposal.files.iter().all(|path| {
                        crate::session::safe_repo_path(path)
                            && self
                                .allowed_paths
                                .iter()
                                .any(|allowed| crate::session::scope_covers(allowed, path))
                    }),
                "mission '{}' exceeds the reviewed issue's allowed paths",
                proposal.id
            );
        }
        Ok(())
    }

    pub fn check_snapshot(&self, issue: &Value) -> Result<()> {
        ensure!(
            issue["number"] == self.number
                && issue["updated_at"] == self.updated_at
                && issue["html_url"] == self.url,
            "GitHub issue changed since drafting; regenerate and review the batch"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DriftSuggestion {
    pub id: String,
    pub evidence_id: String,
    pub changed_paths: Vec<String>,
    pub summary: String,
    pub proposal: MissionProposal,
}

fn next_task_number(tasks: &[Value], state: Option<&State>, prefix: &str) -> Result<u64> {
    let mut max_num = 0;
    let needle = format!("{prefix}-");
    let ids = tasks.iter().filter_map(|task| task["id"].as_str()).chain(
        state
            .into_iter()
            .flat_map(|live| live.tasks.keys().map(String::as_str)),
    );
    for id in ids {
        if let Some(suffix) = id.strip_prefix(&needle) {
            let number: u64 = suffix
                .parse()
                .context("existing task number is too large")?;
            max_num = max_num.max(number);
        }
    }
    ensure!(
        max_num <= u64::MAX - MAX_PROPOSALS as u64,
        "task ID range exhausted"
    );
    Ok(max_num + 1)
}

fn prefix_for_swarm(swarm: &str, existing_tasks: &[Value]) -> String {
    if let Some(first) = existing_tasks.first().and_then(|t| t["id"].as_str())
        && let Some((prefix, _)) = first.split_once('-')
    {
        return prefix.to_owned();
    }
    let mut p: String = swarm
        .to_ascii_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    if p.len() < 2 {
        p.push('X');
    }
    p
}

fn extract_mentioned_paths(text_body: &str, allowed_paths: &[String]) -> Vec<String> {
    if allowed_paths.is_empty() {
        return vec![];
    }
    let mut matched = BTreeSet::new();
    for path in allowed_paths {
        let bare = path.trim_end_matches('/');
        if text_body.contains(path.as_str()) || text_body.contains(bare) {
            matched.insert(path.clone());
        }
    }
    if matched.is_empty() {
        allowed_paths.to_vec()
    } else {
        matched.into_iter().collect()
    }
}

fn valid_proposal_id(id: &str) -> bool {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A[A-Z][A-Z0-9]{1,15}-[0-9]{4,}\z").unwrap());
    ID.is_match(id)
}

#[allow(clippy::too_many_arguments)]
pub fn propose_from_issue(
    root: &Path,
    issue: u64,
    title: &str,
    body: &str,
    base_ref: &str,
    allowed_paths: &[String],
    evidence_store: Option<&EvidenceStore>,
    max_missions: usize,
) -> Result<Value> {
    propose_from_issue_with_state(
        root,
        issue,
        title,
        body,
        base_ref,
        allowed_paths,
        evidence_store,
        None,
        max_missions,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn propose_from_issue_with_state(
    root: &Path,
    issue: u64,
    title: &str,
    body: &str,
    base_ref: &str,
    allowed_paths: &[String],
    evidence_store: Option<&EvidenceStore>,
    state: Option<&State>,
    max_missions: usize,
) -> Result<Value> {
    ensure!(issue >= 1, "issue number must be >= 1");
    ensure!(!title.trim().is_empty(), "issue title is required");
    let (policy, existing_tasks) = config::load(root)?;
    let swarm = text(&policy["swarm"]);
    check_journal_swarm(state, swarm)?;
    if policy["paused"] == true || state.is_some_and(|s| s.policy.paused) {
        return Ok(json!({
            "issue": issue,
            "base_ref": base_ref,
            "drafts_only": true,
            "proposals": [],
            "reason": "swarm is paused",
        }));
    }
    let prefix = prefix_for_swarm(swarm, &existing_tasks);
    let mut next_num = next_task_number(&existing_tasks, state, &prefix)?;
    let limit = max_missions.min(MAX_PROPOSALS);
    let combined = format!("{title}\n{body}");
    let focused_paths = extract_mentioned_paths(&combined, allowed_paths);

    // Check if an existing task already targets this exact issue number (boundary-safe).
    let re = Regex::new(&format!(r"(?:^|[^0-9A-Za-z])#{issue}(?:$|[^0-9])")).unwrap();
    let already_covered = existing_tasks.iter().any(|t| {
        let desc = t["description"].as_str().unwrap_or("");
        let obj = t["objective"].as_str().unwrap_or("");
        re.is_match(desc) || re.is_match(obj)
    });
    if already_covered || limit == 0 {
        return Ok(json!({
            "issue": issue,
            "base_ref": base_ref,
            "drafts_only": true,
            "proposals": [],
            "reason": if already_covered { "issue already covered by an existing task" } else { "limit is zero" },
        }));
    }

    let open_conflicts: Vec<String> = state
        .map(|s| {
            s.tasks
                .iter()
                .filter(|(_, t)| !t.status.claimable() && t.status != crate::core::Status::Merged)
                .filter(|(_, t)| {
                    focused_paths.iter().any(|fp| {
                        t.definition
                            .raw_files()
                            .iter()
                            .any(|rf| crate::core::paths_overlap(rf, fp))
                    })
                })
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default();

    let prior_hits = if let Some(store) = evidence_store {
        query_evidence(
            store,
            Some(root),
            Some(base_ref),
            allowed_paths,
            false,
            &combined,
            Utc::now(),
        )
        .unwrap_or_default()
    } else {
        vec![]
    };
    let current_hit = prior_hits
        .iter()
        .find(|h| matches!(h.status, "current" | "disputed"));
    let prior_note = if let Some(hit) = current_hit {
        format!(
            "Verified current evidence {} ({}, outcome={}): {}",
            hit.record.id, hit.status, hit.record.outcome, hit.record.claim
        )
    } else if !open_conflicts.is_empty() {
        format!(
            "Issue #{issue} against {base_ref} (active related task(s): {})",
            open_conflicts.join(", ")
        )
    } else {
        format!("Issue #{issue} opened against pinned revision {base_ref}")
    };

    let mut proposals = vec![];
    // 1. Read-only verification/diagnosis mission (lowest friction, zero container needed).
    if proposals.len() < limit {
        let id = format!("{prefix}-{next_num:04}");
        next_num += 1;
        proposals.push(MissionProposal {
            id,
            swarm: swarm.to_owned(),
            title: truncate_title(&format!("Verify #{issue}: {title}")),
            objective: truncate_objective(&format!(
                "Inspect issue #{issue} at {base_ref} against the allowlisted paths and report exact discrepancies."
            )),
            question: format!("Does the current behavior at {base_ref} match the specification for #{issue}?"),
            evidence_for_doing_it: prior_note.clone(),
            kind: "research".into(),
            priority: 1,
            risk: "low".into(),
            files: focused_paths.clone(),
            acceptance: vec![
                format!("Report cites exact paths and lines at commit {base_ref}"),
                "Discrepancies or confirmation backed by reproducible steps".into(),
            ],
            execution: "none".into(),
            base_ref: base_ref.to_owned(),
            prerequisites: vec![],
        });
    }

    // 2. Bounded correction / test mission if the issue specifies code or docs paths.
    if proposals.len() < limit && !focused_paths.is_empty() {
        let id = format!("{prefix}-{next_num:04}");
        next_num += 1;
        let docs_only = focused_paths
            .iter()
            .all(|p| p.ends_with(".md") || p.starts_with("docs/"));
        proposals.push(MissionProposal {
            id,
            swarm: swarm.to_owned(),
            title: truncate_title(&format!("Address #{issue}: {title}")),
            objective: truncate_objective(&format!(
                "Prepare a bounded fix for #{issue} within the allowed files and verify it against project checks."
            )),
            question: format!("What minimal change resolves #{issue} without breaking existing callers?"),
            evidence_for_doing_it: prior_note.clone(),
            kind: if docs_only { "documentation" } else { "developer" }.into(),
            priority: 2,
            risk: "low".into(),
            files: focused_paths.clone(),
            acceptance: vec![
                format!("Changes stay inside {}", focused_paths.join(", ")),
                "forgemesh check-config . and project checks pass".into(),
            ],
            execution: if docs_only { "none" } else { "container" }.into(),
            base_ref: base_ref.to_owned(),
            prerequisites: vec![proposals[0].id.clone()],
        });
    }

    // 3. Independent challenger / regression-check mission when non-docs code is in scope.
    if proposals.len() < limit
        && focused_paths
            .iter()
            .any(|p| !p.ends_with(".md") && !p.starts_with("docs/"))
    {
        let id = format!("{prefix}-{next_num:04}");
        proposals.push(MissionProposal {
            id,
            swarm: swarm.to_owned(),
            title: truncate_title(&format!("Challenge fix for #{issue}")),
            objective: truncate_objective(&format!(
                "Independently verify the proposed diagnosis and test edge cases for #{issue} on {base_ref}."
            )),
            question: format!("Are there counterexamples or untouched callers for #{issue}?"),
            evidence_for_doing_it: prior_note,
            kind: "challenger".into(),
            priority: 2,
            risk: "low".into(),
            files: focused_paths,
            acceptance: vec![
                "Independent verification report or regression test attached".into(),
            ],
            execution: "container".into(),
            base_ref: base_ref.to_owned(),
            prerequisites: vec![proposals[0].id.clone()],
        });
    }

    let reused_evidence: Vec<String> = prior_hits
        .iter()
        .filter(|h| matches!(h.status, "current" | "disputed"))
        .map(|h| h.record.id.clone())
        .collect();

    Ok(json!({
        "issue": issue,
        "base_ref": base_ref,
        "drafts_only": true,
        "reused_evidence": reused_evidence,
        "open_conflicts": open_conflicts,
        "proposals": proposals,
    }))
}

fn write_new_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut pending = tempfile::NamedTempFile::new_in(path.parent().context("missing directory")?)?;
    serde_json::to_writer_pretty(&mut pending, value)?;
    writeln!(pending)?;
    pending.as_file().sync_all()?;
    pending
        .persist_noclobber(path)
        .map_err(|error| error.error)
        .with_context(|| format!("creating {}", path.display()))?;
    Ok(())
}

fn sync_tasks_dir(tasks_dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(tasks_dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = tasks_dir;
    Ok(())
}

fn clear_admission(marker: &Path) -> Result<()> {
    let tasks_dir = marker.parent().context("missing tasks directory")?;
    sync_tasks_dir(tasks_dir)?;
    fs::remove_file(marker)?;
    sync_tasks_dir(tasks_dir)
}

fn recover_admission(root: &Path, marker: &Path) -> Result<Value> {
    let tasks_dir = marker.parent().context("missing tasks directory")?;
    let read = |path: &Path| -> Result<Option<Vec<u8>>> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => Ok(Some(fs::read(path)?)),
            Ok(_) => anyhow::bail!("refusing to recover non-file {}", path.display()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
        }
    };
    let Some(bytes) = read(marker)? else {
        return Ok(json!({"rolled_back": []}));
    };
    let tasks: Vec<Value> = serde_json::from_slice(&bytes).context("invalid admission record")?;
    ensure!(
        (1..=MAX_PROPOSALS).contains(&tasks.len()),
        "invalid admission batch size"
    );
    let mut seen = BTreeSet::new();
    let mut created = vec![];
    for task in &tasks {
        let id = text(&task["id"]);
        ensure!(
            valid_proposal_id(id) && seen.insert(id),
            "invalid admission task ID"
        );
        config::validate_task_value(task, id)?;
        let path = tasks_dir.join(format!("{id}.json"));
        if let Some(content) = read(&path)? {
            if root.join(".git").exists() {
                let indexed = Command::new("git")
                    .current_dir(root)
                    .args(["ls-files", "--", &format!(".forgemesh/tasks/{id}.json")])
                    .output()
                    .context("checking the Git index before admission recovery")?;
                ensure!(
                    indexed.status.success() && indexed.stdout.is_empty(),
                    "{} is tracked or staged; inspect it before recovery",
                    path.display()
                );
            }
            let expected = serde_json::to_string_pretty(task)? + "\n";
            ensure!(
                content == expected.as_bytes(),
                "{} changed since admission; inspect it before recovery",
                path.display()
            );
            created.push((id, path));
        }
    }
    for (_, path) in &created {
        fs::remove_file(path)?;
    }
    clear_admission(marker)?;
    Ok(json!({"rolled_back": created.iter().map(|(id, _)| id).collect::<Vec<_>>()}))
}

pub fn recover_batch(root: &Path) -> Result<Value> {
    crate::scaffold::check_directory(root, ".forgemesh/tasks")?;
    let tasks_dir = root.join(".forgemesh/tasks");
    if !tasks_dir.exists() {
        return Ok(json!({"rolled_back": []}));
    }
    let marker = tasks_dir.join(config::PENDING_ADMISSION);
    let _lock = crate::session::SessionState::lock(&marker)?;
    recover_admission(root, &marker)
}

pub fn apply_batch(root: &Path, decision: &BatchDecision) -> Result<Value> {
    apply_batch_with_state(root, decision, None)
}

pub fn apply_batch_with_state(
    root: &Path,
    decision: &BatchDecision,
    state: Option<&State>,
) -> Result<Value> {
    ensure!(
        decision.accept.len() <= MAX_PROPOSALS,
        "cannot admit more than {MAX_PROPOSALS} proposals in one batch"
    );
    crate::scaffold::check_directory(root, ".forgemesh/tasks")?;
    let tasks_dir = root.join(".forgemesh/tasks");
    let marker = tasks_dir.join(config::PENDING_ADMISSION);
    let _lock = if decision.accept.is_empty() {
        None
    } else {
        ensure!(
            root.join(".forgemesh/policy.json").is_file(),
            "project must be initialized before admission"
        );
        fs::create_dir_all(&tasks_dir)?;
        Some(crate::session::SessionState::lock(&marker)?)
    };
    let (policy, existing_tasks) = config::load(root)?;
    let expected_swarm = text(&policy["swarm"]);
    check_journal_swarm(state, expected_swarm)?;
    let resources = config::resources(root)?;
    ensure!(
        policy["paused"] != true && state.is_none_or(|s| !s.policy.paused),
        "swarm is paused; cannot admit missions"
    );
    let existing_ids: BTreeSet<&str> = existing_tasks
        .iter()
        .filter_map(|t| t["id"].as_str())
        .collect();
    let has_git = root.join(".git").exists();
    let head = if has_git && !decision.accept.is_empty() {
        Some(resolve_commit(root, "HEAD")?)
    } else {
        None
    };

    // Check active review queue saturation when state snapshot is available.
    if let Some(live) = state {
        let queue_depth = live.tasks.values().filter(|t| t.status.waiting()).count();
        ensure!(
            queue_depth < live.policy.validation_pressure.high_queue,
            "review queue saturated ({queue_depth}); clear pending reviews before admitting new missions"
        );
    }

    // Phase 1: Pre-validate the ENTIRE batch in memory before touching disk.
    let mut staged = Vec::with_capacity(decision.accept.len());
    let mut combined_tasks = existing_tasks.clone();
    let mut batch_ids: BTreeSet<String> = BTreeSet::new();

    for proposal in &decision.accept {
        ensure!(
            valid_proposal_id(&proposal.id),
            "invalid task id '{}'",
            proposal.id
        );
        ensure!(
            proposal.swarm == expected_swarm,
            "task '{}' swarm '{}' does not match policy '{}'",
            proposal.id,
            proposal.swarm,
            expected_swarm
        );
        ensure!(
            !existing_ids.contains(proposal.id.as_str())
                && state.is_none_or(|live| !live.tasks.contains_key(&proposal.id))
                && batch_ids.insert(proposal.id.clone()),
            "duplicate task id '{}'",
            proposal.id
        );
        let base_ref = if let Some(head) = &head {
            ensure!(
                !proposal.base_ref.trim().is_empty(),
                "task '{}' requires a base_ref",
                proposal.id
            );
            let base = resolve_commit(root, &proposal.base_ref)?;
            let changed = changed_paths(root, &base, head)?;
            ensure!(
                !proposal.files.iter().any(|pattern| changed
                    .iter()
                    .any(|path| crate::core::glob_matches(pattern, path))),
                "task '{}' base_ref '{}' is stale: targeted file(s) changed on HEAD",
                proposal.id,
                proposal.base_ref
            );
            base
        } else {
            proposal.base_ref.clone()
        };
        if let Some(live) = state {
            for existing in live.tasks.values() {
                if existing.status.review() || existing.status.leased() {
                    for pf in &proposal.files {
                        ensure!(
                            !existing
                                .definition
                                .raw_files()
                                .iter()
                                .any(|ef| crate::core::paths_overlap(ef, pf)),
                            "task '{}' file '{}' overlaps active task '{}'",
                            proposal.id,
                            pf,
                            existing.definition.id
                        );
                    }
                }
            }
        }

        let mut task_json = json!({
            "id": proposal.id,
            "swarm": proposal.swarm,
            "title": proposal.title,
            "objective": proposal.objective,
            "description": format!("Question: {}\nRationale: {}", proposal.question, proposal.evidence_for_doing_it),
            "type": proposal.kind,
            "priority": proposal.priority,
            "risk": proposal.risk,
            "files": proposal.files,
            "acceptance": proposal.acceptance,
            "execution": proposal.execution,
            "base_ref": base_ref,
        });
        if !proposal.prerequisites.is_empty() {
            task_json["depends_on"] = json!(proposal.prerequisites);
        }
        config::validate_task_value(&task_json, &format!("{}.json", proposal.id))?;
        combined_tasks.push(task_json.clone());
        staged.push(task_json);
    }

    // Validate combined graph (depends_on, cycles, swarm match, resources) before touching disk.
    config::check_task_collection(&policy, &resources, &combined_tasks)?;

    if !staged.is_empty() {
        // Keep readers closed until the complete batch is durable.
        write_new_json(&marker, &staged)?;
        sync_tasks_dir(&tasks_dir)?;
        #[cfg(unix)]
        fs::File::open(root.join(".forgemesh"))?.sync_all()?;
        for task in &staged {
            let path = tasks_dir.join(format!("{}.json", text(&task["id"])));
            if let Err(error) = write_new_json(&path, task) {
                return match recover_admission(root, &marker) {
                    Ok(_) => Err(error).context("admission rolled back"),
                    Err(recovery) => {
                        Err(error).context(format!("admission recovery blocked: {recovery:#}"))
                    }
                };
            }
        }
        clear_admission(&marker)?;
    }

    Ok(json!({
        "admitted": staged.iter().map(|task| text(&task["id"])).collect::<Vec<_>>(),
        "dismissed": decision.dismiss,
    }))
}

pub fn check_drift(
    root: &Path,
    store: &EvidenceStore,
    from_commit: &str,
    to_commit: &str,
    dismissed_ids: &[String],
    queue_full: bool,
) -> Result<Value> {
    let mut drift_store = DriftStore {
        version: 1,
        pending: vec![],
        dismissed: dismissed_ids.to_vec(),
    };
    check_drift_with_store(
        root,
        store,
        &mut drift_store,
        from_commit,
        to_commit,
        None,
        queue_full,
    )
}

pub fn check_drift_with_store(
    root: &Path,
    store: &EvidenceStore,
    drift_store: &mut DriftStore,
    from_commit: &str,
    to_commit: &str,
    state: Option<&State>,
    queue_full: bool,
) -> Result<Value> {
    let (policy, existing_tasks) = config::load(root)?;
    let swarm = text(&policy["swarm"]);
    check_journal_swarm(state, swarm)?;
    ensure!(
        store.project_id == swarm,
        "evidence store does not belong to swarm '{swarm}'"
    );
    let now = Utc::now();
    let eligible_evidence: BTreeSet<_> = store
        .records
        .iter()
        .filter(|rec| {
            rec.applicability.visibility == "public"
                && rec.reviewed_as_accepted()
                && rec.retained_at(now)
                && !store.tombstones.iter().any(|entry| entry.id == rec.id)
        })
        .map(|rec| rec.id.as_str())
        .collect();
    let mission_exists = |id: &str| {
        existing_tasks.iter().any(|t| t["id"] == id)
            || state.is_some_and(|live| live.tasks.contains_key(id))
    };
    drift_store.pending.retain(|suggestion| {
        suggestion.proposal.swarm == swarm
            && eligible_evidence.contains(suggestion.evidence_id.as_str())
            && !mission_exists(&suggestion.id)
    });
    let review_saturated = queue_full
        || policy["paused"] == true
        || state.is_some_and(|s| {
            let q = s.tasks.values().filter(|t| t.status.waiting()).count();
            s.policy.paused || q >= s.policy.validation_pressure.high_queue
        });
    if review_saturated || from_commit == to_commit {
        return Ok(json!({
            "from": from_commit,
            "to": to_commit,
            "suggestions": [],
            "pending_count": drift_store.pending.len(),
            "dismissed_count": drift_store.dismissed.len(),
            "reason": if review_saturated { "review queue saturated or swarm paused" } else { "no new commits" },
        }));
    }
    if drift_store.pending.len() >= MAX_PROPOSALS {
        return Ok(json!({
            "from": from_commit,
            "to": to_commit,
            "suggestions": [],
            "pending_count": drift_store.pending.len(),
            "dismissed_count": drift_store.dismissed.len(),
            "reason": "maximum pending drift suggestions already outstanding",
        }));
    }
    let from = resolve_commit(root, from_commit)?;
    let to = resolve_commit(root, to_commit)?;
    let changed = changed_paths(root, &from, &to)?;
    if changed.is_empty() {
        return Ok(json!({
            "from": from_commit,
            "to": to_commit,
            "suggestions": [],
            "pending_count": drift_store.pending.len(),
            "dismissed_count": drift_store.dismissed.len(),
        }));
    }

    let prefix = prefix_for_swarm(swarm, &existing_tasks);
    let mut next_num = next_task_number(&existing_tasks, state, &prefix)?;
    let dismissed: BTreeSet<&str> = drift_store.dismissed.iter().map(String::as_str).collect();
    let pending_evidence: BTreeSet<&str> = drift_store
        .pending
        .iter()
        .map(|s| s.evidence_id.as_str())
        .collect();
    let mut suggestions: Vec<DriftSuggestion> = vec![];

    for rec in &store.records {
        if drift_store.pending.len() + suggestions.len() >= MAX_PROPOSALS {
            break;
        }
        if dismissed.contains(rec.id.as_str()) || pending_evidence.contains(rec.id.as_str()) {
            continue;
        }
        if existing_tasks.iter().any(|t| {
            t["description"]
                .as_str()
                .is_some_and(|d| d.contains(&rec.id))
                || t["objective"].as_str().is_some_and(|o| o.contains(&rec.id))
        }) {
            continue;
        }
        if !eligible_evidence.contains(rec.id.as_str()) {
            continue;
        }
        let mut affected = BTreeSet::new();
        for input in &rec.inputs {
            if changed.contains(&input.path) {
                affected.insert(input.path.clone());
            }
        }
        for dep in &rec.applicability.dependent_paths {
            for path in &changed {
                if path == dep
                    || (dep.ends_with('/') && path.starts_with(dep))
                    || crate::core::glob_matches(dep, path)
                {
                    affected.insert(path.clone());
                }
            }
        }
        if affected.is_empty()
            || state.is_some_and(|live| {
                live.tasks.values().any(|task| {
                    (task.status.review() || task.status.leased())
                        && affected.iter().any(|path| {
                            task.definition
                                .raw_files()
                                .iter()
                                .any(|scope| crate::core::paths_overlap(scope, path))
                                || crate::core::strings(&task.submission["files"])
                                    .contains(&path.as_str())
                        })
                })
            })
        {
            continue;
        }
        let changed_paths: Vec<String> = affected.into_iter().collect();
        while drift_store
            .pending
            .iter()
            .any(|suggestion| suggestion.id == format!("{prefix}-{next_num:04}"))
        {
            next_num = next_num.checked_add(1).context("task ID range exhausted")?;
        }
        let id = format!("{prefix}-{next_num:04}");
        next_num = next_num.checked_add(1).context("task ID range exhausted")?;
        suggestions.push(DriftSuggestion {
            id: id.clone(),
            evidence_id: rec.id.clone(),
            changed_paths: changed_paths.clone(),
            summary: format!(
                "Evidence '{}' ({}) may be stale after changes to {} between {} and {}",
                rec.id,
                rec.claim,
                changed_paths.join(", "),
                &from[..from.len().min(8)],
                &to[..to.len().min(8)]
            ),
            proposal: MissionProposal {
                id,
                swarm: swarm.to_owned(),
                title: truncate_title(&format!("Re-check evidence {}", rec.id)),
                objective: truncate_objective(&format!(
                    "Revalidate prior finding '{}' at {} after edits to {}.",
                    rec.id,
                    to,
                    changed_paths.join(", ")
                )),
                question: format!("Does prior claim '{}' still hold at {to}?", rec.claim),
                evidence_for_doing_it: format!(
                    "Changed paths since {}: {}",
                    rec.applicability.latest_revision,
                    changed_paths.join(", ")
                ),
                kind: "research".into(),
                priority: 2,
                risk: "low".into(),
                files: changed_paths,
                acceptance: vec![format!("Observation updated and bound to commit {to}")],
                execution: "none".into(),
                base_ref: to.clone(),
                prerequisites: vec![],
            },
        });
    }

    drift_store.pending.extend(suggestions.clone());

    Ok(json!({
        "from": from_commit,
        "to": to_commit,
        "suggestions": suggestions,
        "pending_count": drift_store.pending.len(),
        "dismissed_count": drift_store.dismissed.len(),
    }))
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if out.len() < text.len() {
        while out.chars().count() >= limit {
            out.pop();
        }
        out.push('…');
    }
    out
}

fn truncate_title(text: &str) -> String {
    truncate_chars(text, 120)
}

fn truncate_objective(text: &str) -> String {
    truncate_chars(text, 500)
}
