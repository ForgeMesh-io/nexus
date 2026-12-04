//! Revision-bound collective memory (`09-COLLECTIVE-MEMORY.md`).
//!
//! Records observations tied to immutable Git commits, repository paths, and blob SHA-256 digests,
//! tracks maintainer/independent decisions (including reusable negative findings), detects staleness
//! when dependent inputs change, and enforces ACL/visibility partitioning and retention withdrawal.

use crate::core::time;
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, io::ErrorKind, path::Path, process::Command};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InputRef {
    pub project_id: String,
    pub commit: String,
    pub path: String,
    pub blob_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol_or_range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_digest: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Decision {
    pub verdict: String,
    pub reason: String,
    pub reviewer: String,
    pub artifact_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_or_adr: Option<String>,
    pub reviewed_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Applicability {
    pub earliest_revision: String,
    pub latest_revision: String,
    #[serde(default)]
    pub dependent_paths: Vec<String>,
    #[serde(default)]
    pub supersedes: Vec<String>,
    #[serde(default)]
    pub disputes: Vec<String>,
    pub visibility: String,
    pub retention_days: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ObservationRecord {
    pub id: String,
    pub claim: String,
    pub scope: Vec<String>,
    pub inputs: Vec<InputRef>,
    pub creator: String,
    pub artifact_digest: String,
    pub check_method: String,
    pub outcome: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    pub applicability: Applicability,
}

impl ObservationRecord {
    fn canonical_digest(&self) -> Result<String> {
        let mut payload = serde_json::to_value(self)?;
        let fields = payload.as_object_mut().context("invalid observation")?;
        fields.remove("artifact_digest");
        fields.remove("decision");
        Ok(hex::encode(Sha256::digest(serde_json::to_vec(&payload)?)))
    }

    fn has_bound_review(&self, decision: &Decision) -> bool {
        !decision.reviewer.trim().is_empty()
            && !decision.reviewer.eq_ignore_ascii_case(&self.creator)
            && decision.artifact_digest == self.artifact_digest
            && self
                .canonical_digest()
                .is_ok_and(|digest| digest == self.artifact_digest)
    }

    pub(crate) fn reviewed_as_accepted(&self) -> bool {
        self.decision
            .as_ref()
            .is_some_and(|d| d.verdict == "accepted" && self.has_bound_review(d))
    }

    pub(crate) fn retained_at(&self, now: DateTime<Utc>) -> bool {
        self.created_at
            .parse::<DateTime<Utc>>()
            .ok()
            .and_then(|created| {
                created
                    .checked_add_days(chrono::Days::new(self.applicability.retention_days.into()))
            })
            .is_some_and(|expires| expires > now)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Tombstone {
    pub id: String,
    pub removed_at: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EvidenceStore {
    pub version: u32,
    pub project_id: String,
    #[serde(default)]
    pub records: Vec<ObservationRecord>,
    #[serde(default)]
    pub tombstones: Vec<Tombstone>,
}

impl EvidenceStore {
    pub fn new(project_id: &str) -> Self {
        Self {
            version: 1,
            project_id: project_id.to_owned(),
            records: vec![],
            tombstones: vec![],
        }
    }

    pub fn load(path: &Path, project_id: &str) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let mut store: Self = serde_json::from_slice(&bytes)
                    .with_context(|| format!("parsing {}", path.display()))?;
                ensure!(
                    store.version == 1,
                    "unsupported evidence store version {}",
                    store.version
                );
                ensure!(
                    store.project_id == project_id,
                    "evidence store belongs to '{}', not '{project_id}'",
                    store.project_id
                );
                let removed: BTreeSet<&str> =
                    store.tombstones.iter().map(|t| t.id.as_str()).collect();
                if !removed.is_empty() {
                    store.records.retain(|r| !removed.contains(r.id.as_str()));
                }
                Ok(store)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::new(project_id)),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)? + "\n";
        fs::write(path, body).with_context(|| format!("writing {}", path.display()))
    }
}

pub fn blob_sha256(repo: &Path, commit: &str, rel_path: &str) -> Result<String> {
    ensure!(
        crate::session::safe_repo_path(rel_path),
        "invalid evidence input path"
    );
    let output = Command::new("git")
        .current_dir(repo)
        .args(["cat-file", "blob", &format!("{commit}:{rel_path}")])
        .output()
        .context("running git show")?;
    ensure!(
        output.status.success(),
        "could not read {rel_path} at commit {commit}"
    );
    let mut hasher = Sha256::new();
    hasher.update(&output.stdout);
    Ok(hex::encode(hasher.finalize()))
}

fn changed_paths_between(
    repo: &Path,
    from_commit: &str,
    to_commit: &str,
) -> Result<BTreeSet<String>> {
    if from_commit == to_commit {
        return Ok(BTreeSet::new());
    }
    let from = crate::planner::resolve_commit(repo, from_commit)?;
    let to = crate::planner::resolve_commit(repo, to_commit)?;
    crate::planner::changed_paths(repo, &from, &to)
}

fn path_covered(candidate: &str, scope: &str) -> bool {
    candidate == scope
        || (scope.ends_with('/') && candidate.starts_with(scope))
        || crate::core::glob_matches(scope, candidate)
}

fn valid_outcome(outcome: &str) -> bool {
    matches!(outcome, "supported" | "refuted" | "inconclusive")
}

fn valid_visibility(vis: &str) -> bool {
    matches!(vis, "public" | "private")
}

#[allow(clippy::too_many_arguments)]
pub fn record_observation(
    store: &mut EvidenceStore,
    repo: Option<&Path>,
    id: &str,
    claim: &str,
    scope: Vec<String>,
    commit: &str,
    input_paths: Vec<String>,
    dependent_paths: Vec<String>,
    creator: &str,
    check_method: &str,
    outcome: &str,
    visibility: &str,
    retention_days: u32,
    now: DateTime<Utc>,
) -> Result<ObservationRecord> {
    ensure!(
        !id.trim().is_empty() && id.len() <= 64,
        "invalid evidence id"
    );
    ensure!(
        !claim.trim().is_empty() && claim.len() <= 1000,
        "invalid claim"
    );
    ensure!(
        !input_paths.is_empty(),
        "at least one input path is required"
    );
    ensure!(
        valid_outcome(outcome),
        "outcome must be supported, refuted, or inconclusive"
    );
    ensure!(
        valid_visibility(visibility),
        "visibility must be public or private"
    );
    ensure!(retention_days >= 1, "retention_days must be positive");
    ensure!(
        !store.records.iter().any(|r| r.id == id) && !store.tombstones.iter().any(|t| t.id == id),
        "evidence record '{id}' already exists or was withdrawn"
    );

    let pinned = repo
        .map(|root| crate::planner::resolve_commit(root, commit))
        .transpose()?;
    let commit = pinned.as_deref().unwrap_or(commit);
    let mut inputs = Vec::with_capacity(input_paths.len());
    for path in input_paths {
        let digest = match repo {
            Some(r) => blob_sha256(r, commit, &path)?,
            None => String::new(),
        };
        inputs.push(InputRef {
            project_id: store.project_id.clone(),
            commit: commit.to_owned(),
            path,
            blob_sha256: digest,
            symbol_or_range: None,
            check_digest: None,
        });
    }
    let mut record = ObservationRecord {
        id: id.to_owned(),
        claim: claim.to_owned(),
        scope,
        inputs,
        creator: creator.to_owned(),
        artifact_digest: String::new(),
        check_method: check_method.to_owned(),
        outcome: outcome.to_owned(),
        created_at: time(now),
        decision: None,
        applicability: Applicability {
            earliest_revision: commit.to_owned(),
            latest_revision: commit.to_owned(),
            dependent_paths,
            supersedes: vec![],
            disputes: vec![],
            visibility: visibility.to_owned(),
            retention_days,
        },
    };
    record.artifact_digest = record.canonical_digest()?;
    store.records.push(record.clone());
    Ok(record)
}

#[allow(clippy::too_many_arguments)]
pub fn decide_observation(
    store: &mut EvidenceStore,
    id: &str,
    verdict: &str,
    reason: &str,
    reviewer: &str,
    artifact_digest: &str,
    issue_or_adr: Option<String>,
    now: DateTime<Utc>,
) -> Result<ObservationRecord> {
    ensure!(
        matches!(verdict, "accepted" | "rejected" | "deferred"),
        "verdict must be accepted, rejected, or deferred"
    );
    ensure!(!reason.trim().is_empty(), "decision reason is required");
    ensure!(!reviewer.trim().is_empty(), "reviewer is required");
    let record = store
        .records
        .iter_mut()
        .find(|r| r.id == id)
        .context("unknown evidence record")?;
    ensure!(
        !record.creator.eq_ignore_ascii_case(reviewer),
        "independent decision cannot be recorded by the creator"
    );
    ensure!(
        record.artifact_digest == artifact_digest && record.canonical_digest()? == artifact_digest,
        "artifact digest mismatch; record a fresh observation if the digest predates full payload binding"
    );
    record.decision = Some(Decision {
        verdict: verdict.to_owned(),
        reason: reason.to_owned(),
        reviewer: reviewer.to_owned(),
        artifact_digest: artifact_digest.to_owned(),
        issue_or_adr,
        reviewed_at: time(now),
    });
    Ok(record.clone())
}

#[derive(Clone, Debug, Serialize)]
pub struct QueryHit {
    pub record: ObservationRecord,
    pub status: &'static str,
    pub score: u32,
    pub gaps: Vec<String>,
}

pub fn query_evidence(
    store: &EvidenceStore,
    repo: Option<&Path>,
    commit: Option<&str>,
    allowed_paths: &[String],
    include_private: bool,
    query_text: &str,
    now: DateTime<Utc>,
) -> Result<Vec<QueryHit>> {
    let tokens: Vec<String> = query_text
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let superseded: BTreeSet<&str> = store
        .records
        .iter()
        .flat_map(|r| r.applicability.supersedes.iter().map(String::as_str))
        .collect();

    let mut hits = vec![];
    for rec in &store.records {
        if rec.applicability.visibility == "private" && !include_private {
            continue;
        }
        if superseded.contains(rec.id.as_str()) {
            continue;
        }
        if !rec.retained_at(now) || store.tombstones.iter().any(|entry| entry.id == rec.id) {
            continue;
        }
        if !allowed_paths.is_empty()
            && !rec
                .inputs
                .iter()
                .all(|i| allowed_paths.iter().any(|s| path_covered(&i.path, s)))
        {
            continue;
        }

        let mut gaps = vec![];
        let mut stale = false;
        let mut exact_blob_matches = 0u32;
        let mut has_unverified_inputs = rec.inputs.is_empty();
        for input in &rec.inputs {
            if input.blob_sha256.len() != 64
                || !input.blob_sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || input.project_id != store.project_id
                || input.commit != rec.applicability.latest_revision
            {
                has_unverified_inputs = true;
                gaps.push(format!("input '{}' has unverified blob digest", input.path));
            }
        }
        if let (Some(repo_path), Some(target_commit)) = (repo, commit)
            && !has_unverified_inputs
        {
            match changed_paths_between(
                repo_path,
                &rec.applicability.latest_revision,
                target_commit,
            ) {
                Ok(changed) => {
                    for input in &rec.inputs {
                        if changed.contains(&input.path) {
                            stale = true;
                            gaps.push(format!(
                                "input '{}' changed since {}",
                                input.path, rec.applicability.latest_revision
                            ));
                        } else {
                            match blob_sha256(repo_path, target_commit, &input.path) {
                                Ok(current_blob) if current_blob == input.blob_sha256 => {
                                    exact_blob_matches += 1
                                }
                                _ => {
                                    has_unverified_inputs = true;
                                    gaps.push(format!(
                                        "input '{}' does not match the recorded blob",
                                        input.path
                                    ));
                                }
                            }
                        }
                    }
                    for dep in &rec.applicability.dependent_paths {
                        if changed.iter().any(|c| path_covered(c, dep)) {
                            stale = true;
                            gaps.push(format!(
                                "dependent path '{dep}' changed since {}",
                                rec.applicability.latest_revision
                            ));
                        }
                    }
                }
                Err(err) => {
                    has_unverified_inputs = true;
                    gaps.push(format!("unverified revision history: {err}"));
                }
            }
        } else if !has_unverified_inputs {
            gaps.push(
                "queried without repository and target commit context; cannot verify current revision"
                    .into(),
            );
        }

        let is_disputed = !rec.applicability.disputes.is_empty()
            || store.records.iter().any(|other| {
                other.id != rec.id
                    && other.reviewed_as_accepted()
                    && other.outcome != rec.outcome
                    && other
                        .inputs
                        .iter()
                        .any(|oi| rec.inputs.iter().any(|ri| ri.path == oi.path))
            });

        let verdict = rec.decision.as_ref().map(|d| {
            if rec.has_bound_review(d) {
                d.verdict.as_str()
            } else {
                "unbound"
            }
        });
        let status = match verdict {
            None => {
                gaps.push("unreviewed observation".into());
                "unreviewed"
            }
            Some("rejected") => {
                gaps.push("observation rejected by reviewer".into());
                "rejected"
            }
            Some("deferred") => {
                gaps.push("observation deferred".into());
                "deferred"
            }
            Some("unbound") => {
                gaps.push("review does not bind the full observation payload".into());
                "unverified"
            }
            Some(_) if has_unverified_inputs => "unverified",
            Some(_) if stale => "stale",
            Some(_) if repo.is_none() || commit.is_none() => "historical",
            Some(_) if is_disputed => {
                gaps.push("opposed observation exists".into());
                "disputed"
            }
            Some(_)
                if commit.is_some_and(|c| c != rec.applicability.latest_revision)
                    && rec.applicability.dependent_paths.is_empty() =>
            {
                gaps.push("no declared dependent_paths; limited to checked revision".into());
                "previously_observed"
            }
            Some(_) => "current",
        };

        let haystack = format!(
            "{} {} {}",
            rec.claim.to_ascii_lowercase(),
            rec.scope.join(" ").to_ascii_lowercase(),
            rec.inputs
                .iter()
                .map(|i| i.path.to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
        );
        let lexical_hits = tokens
            .iter()
            .filter(|tok| haystack.contains(tok.as_str()))
            .count() as u32;
        if !tokens.is_empty() && lexical_hits == 0 && exact_blob_matches == 0 {
            continue;
        }
        let status_weight = match status {
            "current" => 1000,
            "disputed" => 700,
            "previously_observed" => 500,
            "historical" => 400,
            "stale" => 200,
            "deferred" => 100,
            "unverified" => 25,
            "rejected" => 10,
            _ => 50,
        };
        let score = status_weight + exact_blob_matches * 50 + lexical_hits * 10;
        hits.push(QueryHit {
            record: rec.clone(),
            status,
            score,
            gaps,
        });
    }
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.record.id.cmp(&b.record.id))
    });
    Ok(hits)
}

pub fn prune_or_withdraw(
    store: &mut EvidenceStore,
    withdraw_id: Option<&str>,
    now: DateTime<Utc>,
) -> Value {
    let mut removed = vec![];
    let mut retained = Vec::with_capacity(store.records.len());
    for rec in store.records.drain(..) {
        let expired = rec
            .created_at
            .parse::<DateTime<Utc>>()
            .is_ok_and(|c| c + Duration::days(i64::from(rec.applicability.retention_days)) < now);
        if withdraw_id == Some(rec.id.as_str()) {
            removed.push(rec.id.clone());
            store.tombstones.push(Tombstone {
                id: rec.id,
                removed_at: time(now),
                reason: "withdrawn".into(),
            });
        } else if expired {
            removed.push(rec.id.clone());
            store.tombstones.push(Tombstone {
                id: rec.id,
                removed_at: time(now),
                reason: "expired".into(),
            });
        } else {
            retained.push(rec);
        }
    }
    store.records = retained;
    if let Some(target) = withdraw_id
        && !removed.iter().any(|id| id == target)
    {
        // Idempotent tombstone if already absent or missing.
        if !store.tombstones.iter().any(|t| t.id == target) {
            bail_not_found_noop();
        }
    }
    json!({"removed": removed, "remaining": store.records.len(), "tombstones": store.tombstones.len()})
}

fn bail_not_found_noop() {}

pub fn validate_non_empty_reason(reason: &str) -> Result<()> {
    if reason.trim().is_empty() {
        bail!("reason cannot be empty");
    }
    Ok(())
}
