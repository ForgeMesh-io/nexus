use crate::core::{self, Clock, State};
use crate::scheduler;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use url::Url;

/// Overall lifecycle state of a bounded session harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Active,
    Paused,
    Completed,
    Stopped,
}

/// Qualified reason why a session halted or chose no new mission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminationReason {
    ManualStop,
    MissionCompleted,
    MissionBlocked,
    ShortLimitReached,
    ProviderQuotaRefused,
    Revoked,
    Paused,
    EmptyQueue,
}

/// Currently held mission tracked in the harness state file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveMission {
    pub task_id: String,
    pub role: String,
    pub issue: Option<u64>,
    pub lease_expires: Option<String>,
    pub scope: Vec<String>,
}

/// Durable receipt of the most recent recorded action in the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionReceipt {
    pub action: String,
    pub task_id: String,
    pub scope: Vec<String>,
    pub commit: Option<String>,
    pub reference: Option<String>,
    pub at: String,
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct ReceiptKey {
    action: String,
    task_id: String,
    commit: Option<String>,
    reference: String,
}

impl SessionReceipt {
    fn key(&self) -> Option<ReceiptKey> {
        let reference = self.reference.as_deref()?.trim();
        (!reference.is_empty()).then(|| ReceiptKey {
            action: self.action.clone(),
            task_id: self.task_id.clone(),
            commit: self.commit.clone(),
            reference: reference.to_owned(),
        })
    }
}

/// Audit event appended when the session starts, reconciles, or terminates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub at: String,
    pub kind: String,
    pub detail: String,
}

/// Creation parameters for starting a new session harness record.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub project: String,
    pub repo: String,
    pub scope: Vec<String>,
    pub actor: String,
    pub mode: String,
    pub allowed_tools: Vec<String>,
    pub allowed_destinations: Vec<String>,
    pub max_actions: Option<u64>,
    pub max_minutes: Option<u32>,
    pub resources: Vec<String>,
}

/// Persisted session harness state stored with owner-only permissions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionState {
    pub version: u32,
    pub project: String,
    pub repo: String,
    pub scope: Vec<String>,
    pub actor: String,
    pub mode: String,
    pub allowed_tools: Vec<String>,
    pub allowed_destinations: Vec<String>,
    pub max_actions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deadline: Option<Clock>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    resources: BTreeSet<String>,
    pub actions_used: u64,
    pub active_mission: Option<ActiveMission>,
    pub last_receipt: Option<SessionReceipt>,
    pub status: SessionStatus,
    pub terminal_reason: Option<TerminationReason>,
    pub revoked: bool,
    pub updated_at: String,
    pub history: Vec<SessionEvent>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    recorded_receipts: BTreeSet<ReceiptKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_dispatch: Option<PendingDispatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_settlement: Option<Settlement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invitation: Option<Invitation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invitation {
    pub registry: String,
    pub anchor: String,
    pub cache: PathBuf,
}

impl Invitation {
    pub fn check(&self, project: &str, repo: &str) -> Result<()> {
        let manifest = crate::verify::verify(&self.registry, &self.anchor, project, &self.cache)
            .context("verifying signed invitation")?;
        let signed_repo = core::text(&manifest["repository"]);
        ensure!(
            signed_repo.eq_ignore_ascii_case(&format!("https://github.com/{repo}")),
            "repository does not match the signed invitation"
        );
        ensure!(
            manifest["status"] != "paused",
            "the signed invitation is paused"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingDispatch {
    reservation: String,
    issue: u64,
    command: Value,
    commit: Option<String>,
    scope: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settlement {
    reservation: String,
    pub state: String,
    receipt: Option<SessionReceipt>,
}

pub struct Dispatch<'a> {
    pub issue: u64,
    pub tool: &'a str,
    pub command: &'a str,
    pub commit: Option<&'a str>,
}

const MARKER_PREFIX: &str = "<!-- fm-session:";

pub(crate) fn reservation_marker(body: &str) -> Option<(&str, Option<&str>)> {
    let (command, marker) = body.trim_end().split_once('\n')?;
    if !command.starts_with("/fm ") {
        return None;
    }
    let payload = marker.strip_prefix(MARKER_PREFIX)?.strip_suffix(" -->")?;
    let (id, commit) = payload
        .split_once(' ')
        .map_or((payload, None), |(id, sha)| (id, Some(sha)));
    (id.len() == 32
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && commit.is_none_or(|sha| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())))
    .then_some((id, commit))
}

/// Next step computed by reconciling persisted session state with the live journal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResumeDecision {
    pub action: String,
    pub reason: String,
    pub reconciled_expired_lease: Option<String>,
    pub mission: Option<Value>,
    pub recommendation: Option<Value>,
    pub terminal_reason: Option<TerminationReason>,
}

fn validate_destination_entry(entry: &str) -> Result<String> {
    let trimmed = entry.trim();
    ensure!(!trimmed.is_empty(), "allowed destination cannot be empty");
    let url = if trimmed.contains("://") {
        Url::parse(trimmed).with_context(|| format!("invalid destination URL: {trimmed}"))?
    } else {
        ensure!(
            !trimmed.contains('/') && !trimmed.contains(' '),
            "destination host must not contain paths or spaces: {trimmed}"
        );
        Url::parse(&format!("https://{trimmed}"))
            .with_context(|| format!("invalid destination host: {trimmed}"))?
    };
    let scheme = url.scheme();
    ensure!(
        matches!(scheme, "https" | "http"),
        "unsupported destination scheme `{scheme}`"
    );
    ensure!(url.host_str().is_some(), "destination is missing a host");
    Ok(trimmed.to_owned())
}

fn destination_matches(allowed: &str, candidate: &Url) -> bool {
    if allowed.contains("://") {
        let Ok(base) = Url::parse(allowed) else {
            return false;
        };
        if base.scheme() != candidate.scheme()
            || base.host_str() != candidate.host_str()
            || base.port_or_known_default() != candidate.port_or_known_default()
        {
            return false;
        }
        let base_path = base.path().trim_end_matches('/');
        base_path.is_empty()
            || candidate.path() == base_path
            || candidate
                .path()
                .strip_prefix(base_path)
                .is_some_and(|suffix| suffix.starts_with('/'))
    } else {
        candidate
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case(allowed))
    }
}

fn reject_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("refusing symlinked session path {}", path.display())
        }
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("inspecting {}", path.display())),
    }
}

fn write_private_json(path: &Path, value: &impl Serialize, replace: bool) -> Result<()> {
    reject_symlink(path)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let bytes = serde_json::to_vec_pretty(value)?;
    let mut tmp = NamedTempFile::new_in(parent)
        .with_context(|| format!("creating temporary file in {}", parent.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o600))?;
    }
    tmp.write_all(&bytes)?;
    tmp.write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map_err(|e| e.error)
    .with_context(|| format!("persisting {}", path.display()))?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

pub(crate) fn safe_repo_path(path: &str) -> bool {
    !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

pub(crate) fn scope_covers(scope: &str, path: &str) -> bool {
    if scope == path {
        return true;
    }
    if !path.contains(['*', '?', '[']) {
        return core::glob_matches(scope, path);
    }
    // shortcut: prove glob inclusion only for identical or literal-prefix scopes;
    // use concrete paths or broader prefix scopes until general inclusion is needed.
    let prefix = scope.trim_end_matches('*');
    prefix != scope && !prefix.contains(['*', '?', '[']) && path.starts_with(prefix)
}

impl SessionState {
    /// Default persistent location for a repository's private harness session file.
    pub fn default_path(root: &Path) -> PathBuf {
        root.join(".forgemesh").join("session.json")
    }

    /// Initializes a new bounded session record without setting an unrequested ceiling.
    pub fn start(cfg: SessionConfig, now: Clock) -> Result<Self> {
        ensure!(!cfg.project.trim().is_empty(), "project cannot be empty");
        ensure!(
            crate::github::valid_repo(cfg.repo.trim()),
            "repository must be OWNER/REPO"
        );
        ensure!(!cfg.actor.trim().is_empty(), "actor cannot be empty");
        ensure!(
            matches!(cfg.mode.as_str(), "auto" | "develop" | "validate"),
            "session mode must be `auto`, `develop`, or `validate`"
        );
        if let Some(limit) = cfg.max_actions {
            ensure!(limit > 0, "max_actions must be >= 1 when specified");
        }
        let deadline = cfg
            .max_minutes
            .map(|minutes| {
                ensure!(minutes > 0, "max_minutes must be >= 1 when specified");
                now.checked_add_signed(chrono::Duration::minutes(i64::from(minutes)))
                    .context("session deadline is out of range")
            })
            .transpose()?;
        let mut allowed_destinations = Vec::with_capacity(cfg.allowed_destinations.len());
        for d in &cfg.allowed_destinations {
            allowed_destinations.push(validate_destination_entry(d)?);
        }
        let scope: Vec<_> = cfg.scope.into_iter().map(|s| s.trim().to_owned()).collect();
        ensure!(
            scope.iter().all(|s| safe_repo_path(s)),
            "scope paths must be relative to the repository"
        );
        ensure!(
            cfg.resources
                .iter()
                .all(|id| crate::config::valid_resource_id(id)),
            "invalid resource identifier; pass an ID, not a path"
        );
        let allowed_tools = cfg
            .allowed_tools
            .into_iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        let at = core::time(now);
        Ok(Self {
            version: 1,
            project: cfg.project.trim().to_owned(),
            repo: cfg.repo.trim().to_owned(),
            scope,
            actor: cfg.actor.trim().to_owned(),
            mode: cfg.mode,
            allowed_tools,
            allowed_destinations,
            max_actions: cfg.max_actions,
            deadline,
            resources: cfg.resources.into_iter().collect(),
            actions_used: 0,
            active_mission: None,
            last_receipt: None,
            status: SessionStatus::Active,
            terminal_reason: None,
            revoked: false,
            updated_at: at.clone(),
            history: vec![SessionEvent {
                at,
                kind: "started".to_owned(),
                detail: "session initialized".to_owned(),
            }],
            recorded_receipts: BTreeSet::new(),
            pending_dispatch: None,
            last_settlement: None,
            invitation: None,
        })
    }

    /// Loads persisted session state from disk while rejecting symlinks.
    pub fn load(path: &Path) -> Result<Self> {
        reject_symlink(path)?;
        let raw =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut parsed: Self =
            serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
        ensure!(
            parsed.version == 1,
            "unsupported session version {}",
            parsed.version
        );
        if let Some(key) = parsed.last_receipt.as_ref().and_then(SessionReceipt::key) {
            parsed.recorded_receipts.insert(key);
        }
        Ok(parsed)
    }

    /// Atomically persists session state with `0600` file permissions on Unix.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_private_json(path, self, true)
    }

    pub fn create(&self, path: &Path) -> Result<()> {
        write_private_json(path, self, false)
    }

    /// Serializes CLI read-modify-write cycles across atomic state file replacements.
    pub fn lock(path: &Path) -> Result<File> {
        let name = path.file_name().context("missing session file name")?;
        let mut lock_name = name.to_os_string();
        lock_name.push(".lock");
        let lock_path = path.with_file_name(lock_name);
        reject_symlink(&lock_path)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options
            .open(&lock_path)
            .with_context(|| format!("opening {}", lock_path.display()))?;
        lock.lock()
            .with_context(|| format!("locking {}", lock_path.display()))?;
        Ok(lock)
    }

    fn push_event(&mut self, at: Clock, kind: &str, detail: impl Into<String>) {
        self.updated_at = core::time(at);
        self.history.push(SessionEvent {
            at: self.updated_at.clone(),
            kind: kind.to_owned(),
            detail: detail.into(),
        });
        if self.history.len() > 64 {
            let drain = self.history.len() - 64;
            self.history.drain(0..drain);
        }
    }

    /// Verifies that a tool is within the session's permitted tool allowlist.
    pub fn check_tool(&self, tool: &str) -> Result<()> {
        if self.allowed_tools.is_empty() {
            return Ok(());
        }
        ensure!(
            self.allowed_tools.iter().any(|t| t == tool),
            "tool `{tool}` is not in session allowed_tools"
        );
        Ok(())
    }

    /// Verifies that a remote URL is within the session's permitted destination allowlist.
    pub fn check_destination(&self, raw_url: &str) -> Result<()> {
        if self.allowed_destinations.is_empty() {
            return Ok(());
        }
        let url = Url::parse(raw_url)
            .with_context(|| format!("invalid session destination `{raw_url}`"))?;
        ensure!(
            self.allowed_destinations
                .iter()
                .any(|allowed| destination_matches(allowed, &url)),
            "destination `{raw_url}` is outside session allowed_destinations"
        );
        Ok(())
    }

    fn path_in_scope(&self, path: &str) -> bool {
        safe_repo_path(path) && self.scope.iter().any(|scope| scope_covers(scope, path))
    }

    fn task_in_scope(&self, files: &[String]) -> bool {
        self.scope.is_empty()
            || (!files.is_empty() && files.iter().all(|path| self.path_in_scope(path)))
    }

    fn deadline_reached(&self, now: Clock) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }

    fn same_scope_in_flight(&self, state: &State, candidate_id: &str, files: &[String]) -> bool {
        let overlaps = |existing: &[String]| {
            existing
                .iter()
                .any(|a| files.iter().any(|b| core::paths_overlap(a, b)))
        };
        let submitted_by_actor = state.tasks.values().any(|t| {
            t.definition.id != candidate_id
                && t.status.review()
                && t.claimant
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&self.actor))
                && overlaps(t.definition.raw_files())
        });
        if submitted_by_actor {
            return true;
        }
        self.last_receipt.as_ref().is_some_and(|r| {
            r.task_id != candidate_id
                && state
                    .tasks
                    .get(&r.task_id)
                    .is_some_and(|t| t.status.leased() || t.status.review())
                && overlaps(&r.scope)
        })
    }

    /// Reconciles active/expired leases against the journal and selects the next safe action.
    pub fn reconcile_and_plan(
        &mut self,
        state: &State,
        capabilities: &HashSet<String>,
        allowed_executions: &HashSet<String>,
        revoked_external: bool,
        recover_after_quota: bool,
        now: Clock,
    ) -> Result<ResumeDecision> {
        ensure!(
            state.policy.swarm_name() == self.project,
            "session project `{}` does not match journal project `{}`",
            self.project,
            state.policy.swarm_name()
        );

        if self.revoked || revoked_external {
            self.revoked = true;
            self.status = SessionStatus::Stopped;
            self.terminal_reason = Some(TerminationReason::Revoked);
            self.push_event(now, "revoked", "project or caller access revoked");
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: "session halted: project or caller has been revoked".to_owned(),
                reconciled_expired_lease: None,
                mission: None,
                recommendation: None,
                terminal_reason: self.terminal_reason,
            });
        }

        if self.status == SessionStatus::Stopped {
            if recover_after_quota
                && self.terminal_reason == Some(TerminationReason::ProviderQuotaRefused)
            {
                self.status = SessionStatus::Active;
                self.terminal_reason = None;
                self.push_event(now, "quota_recovered", "resumed after provider quota cut");
            } else {
                let reason = self
                    .terminal_reason
                    .unwrap_or(TerminationReason::ManualStop);
                return Ok(ResumeDecision {
                    action: "halted".to_owned(),
                    reason: format!("session already stopped ({reason:?})"),
                    reconciled_expired_lease: None,
                    mission: None,
                    recommendation: None,
                    terminal_reason: Some(reason),
                });
            }
        }

        if let Some(reason) = self.invitation_end() {
            self.finish_invitation(reason);
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: format!("invitation ended ({reason:?})"),
                reconciled_expired_lease: None,
                mission: None,
                recommendation: None,
                terminal_reason: self.terminal_reason,
            });
        }

        if self.deadline_reached(now) {
            self.status = SessionStatus::Completed;
            self.terminal_reason = Some(TerminationReason::ShortLimitReached);
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: "session deadline reached".to_owned(),
                reconciled_expired_lease: None,
                mission: None,
                recommendation: None,
                terminal_reason: self.terminal_reason,
            });
        }

        if self.pending_dispatch.is_some() {
            return Ok(ResumeDecision {
                action: "awaiting_receipt".to_owned(),
                reason: "settle the pending dispatch against the journal before doing more work"
                    .to_owned(),
                reconciled_expired_lease: None,
                mission: None,
                recommendation: None,
                terminal_reason: None,
            });
        }

        if self.status == SessionStatus::Completed
            && self.terminal_reason == Some(TerminationReason::ShortLimitReached)
        {
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: "short limit already reached; budget is not reset across restarts"
                    .to_owned(),
                reconciled_expired_lease: None,
                mission: None,
                recommendation: None,
                terminal_reason: self.terminal_reason,
            });
        }

        let capabilities = capabilities
            .iter()
            .filter(|tag| !tag.starts_with("resource:"))
            .cloned()
            .chain(self.resources.iter().map(|id| format!("resource:{id}")))
            .collect::<HashSet<_>>();

        // Reconcile the live lease owned by this actor from the authoritative journal.
        let mut held_entries = state.tasks.values().filter(|t| {
            t.claimant
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case(&self.actor))
                && t.status.leased()
        });
        let held_entry = held_entries.next();
        let multiple_leases = held_entries.next().is_some();

        // A delayed claim receipt can arrive after the lease has already expired.
        let invited_task = self
            .active_mission
            .as_ref()
            .map(|m| &m.task_id)
            .or_else(|| {
                self.last_receipt
                    .as_ref()
                    .filter(|r| matches!(r.action.as_str(), "claim" | "renew"))
                    .map(|r| &r.task_id)
            });
        if self.invitation.is_some()
            && let Some(id) = invited_task
            && held_entry.is_none_or(|t| t.definition.id != *id)
        {
            let id = id.clone();
            self.active_mission = None;
            self.finish_invitation(TerminationReason::MissionBlocked);
            self.push_event(now, "lease_lost", format!("no longer holding {id}"));
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: format!("invited mission {id} is no longer held"),
                reconciled_expired_lease: state
                    .tasks
                    .get(&id)
                    .filter(|t| t.status.claimable())
                    .map(|_| id),
                mission: None,
                recommendation: None,
                terminal_reason: self.terminal_reason,
            });
        }
        let mut reconciled_expired_lease = None;
        if let Some(prev) = self.active_mission.clone() {
            let still_same = held_entry.is_some_and(|t| t.definition.id == prev.task_id);
            if !still_same {
                match state.tasks.get(&prev.task_id) {
                    Some(t) if t.status.claimable() => {
                        reconciled_expired_lease = Some(prev.task_id.clone());
                        self.push_event(
                            now,
                            "lease_expired_reconciled",
                            format!(
                                "lease on {} expired and returned to {}",
                                prev.task_id, t.status
                            ),
                        );
                    }
                    Some(t) => {
                        self.push_event(
                            now,
                            "mission_reconciled",
                            format!("{} moved to {}", prev.task_id, t.status),
                        );
                    }
                    None => {
                        self.push_event(
                            now,
                            "mission_reconciled",
                            format!("{} no longer present in journal", prev.task_id),
                        );
                    }
                }
                self.active_mission = None;
            }
        }

        if let Some(held) = held_entry {
            let role = if self.mode == "validate" {
                "validate"
            } else {
                "develop"
            };
            let active = ActiveMission {
                task_id: held.definition.id.clone(),
                role: role.to_owned(),
                issue: self
                    .active_mission
                    .as_ref()
                    .filter(|mission| mission.task_id == held.definition.id)
                    .and_then(|mission| mission.issue),
                lease_expires: held.lease_expires.map(core::time),
                scope: held.definition.raw_files().to_vec(),
            };
            self.active_mission = Some(active.clone());

            let blocked = if multiple_leases {
                Some("multiple leases held; reconcile them before resuming the session")
            } else if self.mode == "validate"
                || !self.task_in_scope(held.definition.raw_files())
                || !allowed_executions.contains(held.definition.execution.as_str())
                || !held
                    .definition
                    .hardware
                    .iter()
                    .all(|tag| capabilities.contains(tag))
            {
                Some("held mission is outside the session scope, role or available execution modes")
            } else {
                None
            };
            if let Some(reason) = blocked {
                self.push_event(now, "held_mission_blocked", reason);
                return Ok(ResumeDecision {
                    action: "halted".to_owned(),
                    reason: reason.to_owned(),
                    reconciled_expired_lease,
                    mission: None,
                    recommendation: None,
                    terminal_reason: None,
                });
            }

            if state.policy.paused {
                self.status = SessionStatus::Paused;
                self.terminal_reason = Some(TerminationReason::Paused);
                self.push_event(now, "paused", "project paused by maintainer");
                return Ok(ResumeDecision {
                    action: "halted".to_owned(),
                    reason: "project is paused; active mission held without issuing new actions"
                        .to_owned(),
                    reconciled_expired_lease,
                    mission: None,
                    recommendation: None,
                    terminal_reason: Some(TerminationReason::Paused),
                });
            }

            if self
                .max_actions
                .is_some_and(|limit| self.actions_used >= limit)
            {
                self.status = SessionStatus::Completed;
                self.terminal_reason = Some(TerminationReason::ShortLimitReached);
                self.push_event(
                    now,
                    "short_limit_reached",
                    format!("reached configured limit ({})", self.actions_used),
                );
                return Ok(ResumeDecision {
                    action: "halted".to_owned(),
                    reason: "configured action limit reached".to_owned(),
                    reconciled_expired_lease,
                    mission: None,
                    recommendation: None,
                    terminal_reason: self.terminal_reason,
                });
            }

            self.status = SessionStatus::Active;
            self.terminal_reason = None;
            self.push_event(
                now,
                "resumed_active_mission",
                format!("continuing held mission {}", held.definition.id),
            );
            return Ok(ResumeDecision {
                action: "resume_mission".to_owned(),
                reason: format!(
                    "resuming held mission `{}` without double-claiming",
                    held.definition.id
                ),
                reconciled_expired_lease,
                mission: Some(json!({
                    "id": held.definition.id,
                    "status": held.status,
                    "execution": held.definition.execution,
                    "files": held.definition.raw_files(),
                    "lease_expires": active.lease_expires,
                })),
                recommendation: None,
                terminal_reason: None,
            });
        }

        if state.policy.paused {
            self.status = SessionStatus::Paused;
            self.terminal_reason = Some(TerminationReason::Paused);
            self.push_event(now, "paused", "project paused by maintainer");
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: "project is paused; refusing new mission selection".to_owned(),
                reconciled_expired_lease,
                mission: None,
                recommendation: None,
                terminal_reason: Some(TerminationReason::Paused),
            });
        }

        if self
            .max_actions
            .is_some_and(|limit| self.actions_used >= limit)
        {
            self.status = SessionStatus::Completed;
            self.terminal_reason = Some(TerminationReason::ShortLimitReached);
            self.push_event(
                now,
                "short_limit_reached",
                format!("reached configured limit ({})", self.actions_used),
            );
            return Ok(ResumeDecision {
                action: "halted".to_owned(),
                reason: "configured action limit reached".to_owned(),
                reconciled_expired_lease,
                mission: None,
                recommendation: None,
                terminal_reason: self.terminal_reason,
            });
        }

        self.status = SessionStatus::Active;
        self.terminal_reason = None;
        let rec = scheduler::recommend_eligible(
            state,
            &self.actor,
            &capabilities,
            allowed_executions,
            &self.project,
            |task| {
                let definition = &task.definition;
                if (self.mode == "develop" && task.status.review())
                    || (self.mode == "validate" && task.status.claimable())
                    || !self.task_in_scope(definition.raw_files())
                    || self.same_scope_in_flight(state, &definition.id, definition.raw_files())
                {
                    return false;
                }
                self.scope.is_empty()
                    || task.submission["files"].as_array().is_none_or(|files| {
                        files
                            .iter()
                            .all(|file| file.as_str().is_some_and(|path| self.path_in_scope(path)))
                    })
            },
        );
        let filter_ids = |key: &str| -> Vec<String> {
            rec[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .map(str::to_owned)
                .collect()
        };

        let validate_ids = filter_ids("validate");
        let claim_ids = filter_ids("claim");

        let picked = match self.mode.as_str() {
            "validate" => validate_ids
                .first()
                .map(|id| ("recommend_validate", id.clone())),
            "develop" => claim_ids.first().map(|id| ("recommend_claim", id.clone())),
            _ => {
                if core::text(&rec["mode"]) == "validate" && !validate_ids.is_empty() {
                    Some(("recommend_validate", validate_ids[0].clone()))
                } else {
                    claim_ids
                        .first()
                        .map(|id| ("recommend_claim", id.clone()))
                        .or_else(|| {
                            validate_ids
                                .first()
                                .map(|id| ("recommend_validate", id.clone()))
                        })
                }
            }
        };

        match picked {
            Some((action, id)) => {
                self.push_event(now, action, format!("selected mission {id}"));
                Ok(ResumeDecision {
                    action: action.to_owned(),
                    reason: format!("selected eligible mission `{id}` within session scope"),
                    reconciled_expired_lease,
                    mission: Some(rec["tasks"][&id].clone()),
                    recommendation: Some(rec),
                    terminal_reason: None,
                })
            }
            None => {
                self.terminal_reason = Some(TerminationReason::EmptyQueue);
                self.push_event(now, "idle", "no eligible unblocked mission in scope");
                Ok(ResumeDecision {
                    action: "idle".to_owned(),
                    reason: "no eligible mission in session scope".to_owned(),
                    reconciled_expired_lease,
                    mission: None,
                    recommendation: Some(rec),
                    terminal_reason: Some(TerminationReason::EmptyQueue),
                })
            }
        }
    }

    /// Persist the returned grant before sending its exact body through the approved tool.
    pub fn reserve_dispatch(
        &mut self,
        request: Dispatch<'_>,
        state: &State,
        capabilities: &HashSet<String>,
        executions: &HashSet<String>,
        now: Clock,
    ) -> Result<Value> {
        ensure!(
            self.pending_dispatch.is_none(),
            "a dispatch is already awaiting a receipt"
        );
        ensure!(request.issue > 0, "issue number must be positive");
        ensure!(
            !self.scope.is_empty(),
            "dispatch requires explicitly allowed repository paths"
        );
        ensure!(
            !self.allowed_tools.is_empty() && !self.allowed_destinations.is_empty(),
            "dispatch requires explicitly allowed tools and destinations"
        );
        self.check_tool(request.tool)?;
        let url = format!(
            "https://api.github.com/repos/{}/issues/{}/comments",
            self.repo, request.issue
        );
        self.check_destination(&url)?;
        ensure!(
            request.command.starts_with("/fm ") && !request.command.contains(['\n', '\r']),
            "dispatch requires exactly one /fm command"
        );
        let command = crate::coordinator::parse(request.command)
            .pop()
            .context("missing /fm command")?;
        let action = core::text(&command["kind"]);
        let task_id = core::text(&command["task"]);
        let plan = self.reconcile_and_plan(state, capabilities, executions, false, false, now)?;
        let selected = plan
            .mission
            .as_ref()
            .is_some_and(|mission| mission["id"] == task_id);
        let eligible = selected
            && matches!(
                (action, plan.action.as_str()),
                ("claim", "recommend_claim")
                    | ("vote", "recommend_validate")
                    | ("submit" | "release" | "renew", "resume_mission")
            );
        ensure!(
            eligible,
            "command does not match the session's current eligible mission: {}",
            plan.reason
        );
        let task = &state.tasks[task_id];
        let commit = match action {
            "submit" => {
                let sha = request
                    .commit
                    .context("submit requires the reviewed PR head via --commit")?;
                ensure!(
                    sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                    "submit requires a full Git commit SHA"
                );
                Some(sha.to_ascii_lowercase())
            }
            "vote" => {
                let sha = core::text(&command["sha"]);
                ensure!(
                    request.commit.is_none()
                        && !sha.is_empty()
                        && task.submission["head_sha"] == sha,
                    "vote must name the exact current submitted commit"
                );
                Some(sha.to_owned())
            }
            _ => {
                ensure!(
                    request.commit.is_none(),
                    "--commit is only used with submit"
                );
                None
            }
        };
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce)
            .map_err(|error| anyhow::anyhow!("creating dispatch reservation: {error}"))?;
        let reservation = nonce.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let marker = if action == "submit" {
            format!(
                "{reservation} {}",
                commit.as_deref().context("missing submit revision")?
            )
        } else {
            reservation.clone()
        };
        let body = format!("{}\n{MARKER_PREFIX}{marker} -->", request.command);
        self.actions_used = self
            .actions_used
            .checked_add(1)
            .context("session action count overflow")?;
        self.pending_dispatch = Some(PendingDispatch {
            reservation: reservation.clone(),
            issue: request.issue,
            command,
            commit,
            scope: task.definition.raw_files().to_vec(),
        });
        self.push_event(now, "dispatch_reserved", format!("reserved {reservation}"));
        Ok(json!({"reservation": reservation, "url": url, "body": body}))
    }

    pub fn settle_dispatch(
        &mut self,
        reservation: &str,
        events: &[Value],
        state: &State,
        now: Clock,
    ) -> Result<Settlement> {
        ensure!(
            state.policy.swarm_name() == self.project,
            "journal does not belong to session project"
        );
        if let Some(last) = &self.last_settlement
            && last.reservation == reservation
        {
            return Ok(last.clone());
        }
        let pending = self
            .pending_dispatch
            .as_ref()
            .filter(|p| p.reservation == reservation)
            .context("no matching pending dispatch")?;
        let expected = &pending.command;
        let action = core::text(&expected["kind"]);
        let task_id = core::text(&expected["task"]);
        let mut matches = events.iter().filter(|event| {
            event["session_reservation"] == reservation
                && event["issue"] == pending.issue
                && core::text(&event["actor"]).eq_ignore_ascii_case(&self.actor)
                && ["kind", "task", "sha", "verdict", "evidence"]
                    .iter()
                    .all(|key| event[*key] == expected[*key])
                && (action != "submit"
                    || (if event.get("requested_pr").is_some() {
                        event["requested_pr"] == expected["pr"]
                            && event["requested_head"] == json!(pending.commit)
                    } else {
                        event["submission"]["pr"] == expected["pr"]
                    }))
        });
        let Some(event) = matches.next() else {
            return Ok(Settlement {
                reservation: reservation.to_owned(),
                state: "unknown".to_owned(),
                receipt: None,
            });
        };
        ensure!(
            matches.next().is_none(),
            "multiple coordinator events match this reservation"
        );
        let reference = event["id"]
            .as_str()
            .context("missing coordinator reference")?;
        let decision = state
            .decisions
            .iter()
            .find(|decision| decision["event"] == reference)
            .context("coordinator event has no decision")?;
        let accepted = decision["accepted"] == true;
        let outcome = if !accepted {
            "refused"
        } else if action == "submit"
            && (event["submission"]["pr"] != expected["pr"]
                || event["submission"]["head_sha"] != json!(pending.commit))
        {
            "revision_mismatch"
        } else {
            "accepted"
        };
        let receipt = SessionReceipt {
            action: action.to_owned(),
            task_id: task_id.to_owned(),
            scope: pending.scope.clone(),
            commit: if action == "submit" {
                event["submission"]["head_sha"].as_str().map(str::to_owned)
            } else {
                pending.commit.clone()
            },
            reference: Some(reference.to_owned()),
            at: core::text(&event["time"]).to_owned(),
            outcome: outcome.to_owned(),
        };
        if accepted {
            if let Some(task) = state.tasks.get(task_id).filter(|task| {
                task.status.leased()
                    && task
                        .claimant
                        .as_deref()
                        .is_some_and(|actor| actor.eq_ignore_ascii_case(&self.actor))
            }) {
                self.active_mission = Some(ActiveMission {
                    task_id: task_id.to_owned(),
                    role: "develop".to_owned(),
                    issue: Some(pending.issue),
                    lease_expires: task.lease_expires.map(core::time),
                    scope: task.definition.raw_files().to_vec(),
                });
            } else if self
                .active_mission
                .as_ref()
                .is_some_and(|mission| mission.task_id == task_id)
            {
                self.active_mission = None;
            }
        }
        self.recorded_receipts.extend(receipt.key());
        self.store_receipt(receipt.clone());
        self.pending_dispatch = None;
        self.push_event(now, "dispatch_settled", format!("{reference}: {outcome}"));
        let settlement = Settlement {
            reservation: reservation.to_owned(),
            state: outcome.to_owned(),
            receipt: Some(receipt),
        };
        self.last_settlement = Some(settlement.clone());
        Ok(settlement)
    }

    fn invitation_end(&self) -> Option<TerminationReason> {
        self.invitation.as_ref()?;
        let receipt = self.last_receipt.as_ref()?;
        match (receipt.outcome.as_str(), receipt.action.as_str()) {
            ("accepted" | "ok", "submit" | "vote" | "release") => {
                Some(TerminationReason::MissionCompleted)
            }
            ("accepted" | "ok", _) => None,
            _ => Some(TerminationReason::MissionBlocked),
        }
    }

    fn finish_invitation(&mut self, reason: TerminationReason) {
        self.status = if reason == TerminationReason::MissionCompleted {
            SessionStatus::Completed
        } else {
            SessionStatus::Stopped
        };
        self.terminal_reason = Some(reason);
    }

    fn store_receipt(&mut self, receipt: SessionReceipt) {
        self.last_receipt = Some(receipt);
        if self.status == SessionStatus::Active
            && let Some(reason) = self.invitation_end()
        {
            self.finish_invitation(reason);
        }
    }

    pub fn check_dispatch_deadline(&self, now: Clock) -> Result<()> {
        ensure!(!self.deadline_reached(now), "session deadline reached");
        Ok(())
    }

    /// Records the durable receipt for an executed action and updates budget/active state.
    pub fn record_receipt(
        &mut self,
        receipt: SessionReceipt,
        destination: Option<&str>,
        tool: Option<&str>,
        now: Clock,
    ) -> Result<()> {
        ensure!(
            self.invitation.is_none(),
            "signed sessions require settlement against the GitHub journal"
        );
        if let Some(url) = destination {
            self.check_destination(url)?;
        }
        if let Some(t) = tool {
            self.check_tool(t)?;
        }
        let key = receipt.key();
        if key
            .as_ref()
            .is_some_and(|key| self.recorded_receipts.contains(key))
        {
            return Ok(());
        }
        ensure!(
            self.pending_dispatch.is_none(),
            "settle the pending dispatch using the coordinator journal"
        );
        ensure!(!self.revoked, "cannot record receipt on a revoked session");
        self.check_dispatch_deadline(now)?;
        ensure!(
            self.status == SessionStatus::Active,
            "session is not active"
        );
        ensure!(
            self.max_actions
                .is_none_or(|limit| self.actions_used < limit),
            "configured action limit reached"
        );
        ensure!(
            self.task_in_scope(&receipt.scope),
            "receipt is outside session scope"
        );
        let actions_used = self
            .actions_used
            .checked_add(1)
            .context("session action count overflow")?;
        match receipt.action.as_str() {
            "claim" => {
                ensure!(
                    self.active_mission.is_none(),
                    "session already holds an active mission"
                );
                self.active_mission = Some(ActiveMission {
                    task_id: receipt.task_id.clone(),
                    role: "develop".to_owned(),
                    issue: None,
                    lease_expires: None,
                    scope: receipt.scope.clone(),
                });
            }
            "submit" | "release" | "vote" => {
                if self
                    .active_mission
                    .as_ref()
                    .is_some_and(|m| m.task_id == receipt.task_id)
                {
                    self.active_mission = None;
                }
            }
            other => bail!("unsupported receipt action `{other}`"),
        }
        self.actions_used = actions_used;
        if let Some(key) = key {
            self.recorded_receipts.insert(key);
        }
        let detail = format!(
            "{} {} ({})",
            receipt.action, receipt.task_id, receipt.outcome
        );
        self.store_receipt(receipt);
        self.push_event(now, "receipt_recorded", detail);
        if self
            .max_actions
            .is_some_and(|limit| self.actions_used >= limit)
        {
            self.status = SessionStatus::Completed;
            self.terminal_reason = Some(TerminationReason::ShortLimitReached);
            self.push_event(
                now,
                "short_limit_reached",
                format!("reached configured limit ({})", self.actions_used),
            );
        }
        Ok(())
    }

    /// Halts the session explicitly under operator/user control.
    pub fn stop_manual(&mut self, detail: &str, now: Clock) {
        self.status = SessionStatus::Stopped;
        self.terminal_reason = Some(TerminationReason::ManualStop);
        self.push_event(now, "manual_stop", detail);
    }

    /// Halts the session distinctly on provider quota refusal without releasing active lease state.
    pub fn record_quota_refusal(&mut self, detail: &str, now: Clock) {
        if self.revoked
            || matches!(
                self.status,
                SessionStatus::Stopped | SessionStatus::Completed
            )
        {
            return;
        }
        self.status = SessionStatus::Stopped;
        self.terminal_reason = Some(TerminationReason::ProviderQuotaRefused);
        self.push_event(now, "provider_quota_refused", detail);
    }

    /// Permanently revokes the session on project/caller revocation.
    pub fn revoke(&mut self, detail: &str, now: Clock) {
        self.revoked = true;
        self.status = SessionStatus::Stopped;
        self.terminal_reason = Some(TerminationReason::Revoked);
        self.push_event(now, "revoked", detail);
    }
}
