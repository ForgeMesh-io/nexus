mod capabilities;
mod sandbox;

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use clap::{Args, Parser, Subcommand};
use forgemesh::{
    cases, config, coordinator, core, dashboard, evidence,
    github::{GitHub, valid_repo},
    journal, overlap, pilot, pilot_cli, pilot_http, pilot_mcp, planner, scaffold, scheduler,
    session,
};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    fs,
    io::Read,
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "GitHub-native swarm coordination")]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Verify a signed project manifest against an independently checked root hash.
    Verify {
        #[arg(long)]
        registry: String,
        #[arg(long)]
        anchor: String,
        #[arg(long)]
        swarm: String,
        /// Persistent TUF cache directory (default: ~/.cache/forgemesh/tuf-rust).
        #[arg(long)]
        cache: Option<PathBuf>,
    },
    /// Report coarse local capability tags.
    Capabilities,
    /// Show the verified project's optional resource questions. Does not probe for resources.
    Resources {
        #[arg(default_value = ".")]
        root: PathBuf,
    },
    /// Install the native workflow, policy and first documentation task.
    /// Incompatible policies and symlinked paths are refused before writing.
    Init {
        #[arg(default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        swarm: String,
        #[arg(long)]
        maintainer: String,
        #[arg(long)]
        nexus_ref: String,
        #[arg(long)]
        objective: String,
        #[arg(long)]
        codename: Option<String>,
    },
    /// Validate the local swarm configuration.
    CheckConfig {
        #[arg(default_value = ".")]
        root: PathBuf,
    },
    /// Process the GitHub inbox and publish the swarm state.
    Coordinate {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        state_dir: PathBuf,
        #[arg(long, default_value = ".")]
        config_root: PathBuf,
        #[arg(long)]
        full_scan: bool,
    },
    /// Run a command in a disposable, no-network Docker workspace.
    Sandbox {
        #[arg(long)]
        image: String,
        #[arg(long)]
        source: PathBuf,
        #[command(flatten)]
        limits: sandbox::Limits,
        #[arg(last = true, required = true, num_args = 1..)]
        command: Vec<OsString>,
    },
    /// Test a committed tree in the sandbox and print an unsigned attestation.
    Attest {
        #[arg(long)]
        task_file: PathBuf,
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        image: Option<String>,
        #[arg(long)]
        gpu: bool,
        #[arg(long)]
        include_logs: bool,
    },
    /// Show current task state.
    Status {
        #[command(flatten)]
        source: Source,
        #[arg(long)]
        task: Option<String>,
    },
    /// Recommend work using public state and locally confirmed capabilities.
    Next {
        #[command(flatten)]
        source: Source,
        #[arg(long)]
        actor: String,
        #[arg(long = "capability")]
        capabilities: Vec<String>,
        /// Optional resource identifier confirmed by the human. Never pass a file or device path.
        #[arg(long = "resource")]
        resources: Vec<String>,
        /// Execution modes allowed by this participant (defaults to `none`, plus `container` if Docker/Podman is detected).
        #[arg(long = "execution")]
        executions: Vec<String>,
        /// Only suggest read-only tasks (`execution: "none"` with no validation commands) and skip capability detection.
        #[arg(long)]
        no_execution: bool,
        /// Optional collective-memory store to include public verified findings for eligible tasks.
        #[arg(long)]
        evidence_store: Option<PathBuf>,
        #[arg(long, default_value = "nexus")]
        evidence_project: String,
        /// Optional local git checkout root for verifying collective-memory file digests.
        #[arg(long)]
        repo_root: Option<PathBuf>,
        /// Optional target commit SHA for checking collective-memory currency (defaults to HEAD of --repo-root).
        #[arg(long)]
        commit: Option<String>,
    },
    /// Operator & participant interface for the local SQLite pilot ledger (JSON on stdin).
    /// Actions: initialize, enroll, add-task, discover, claim, submit, release, queue,
    /// review, check-patch, check-record, authorize, decline, begin-dispatch, dispatched,
    /// pending-target, record-publication, revoke, stop, upgrade, resolve-clock, audit,
    /// backup, publish-local, publish-github, propose.
    Pilot { database: PathBuf, action: String },
    /// Loopback-only participant HTTP API for the local SQLite pilot ledger.
    PilotHttp {
        database: PathBuf,
        #[arg(long, default_value_t = 8765)]
        port: u16,
    },
    /// MCP bridge (stdio or loopback Streamable HTTP) to the local participant API.
    PilotMcp {
        port: u16,
        #[arg(long)]
        http: Option<u16>,
    },
    /// Build a schema-validated dashboard.json summary from state/journal.
    Dashboard {
        #[command(flatten)]
        source: Source,
    },
    /// Detect overlapping active submissions deterministically.
    Overlap {
        #[command(flatten)]
        source: Source,
        #[arg(long)]
        files_map: Option<PathBuf>,
    },
    /// Export reviewed public cases for static portal inspection.
    ExportCases {
        #[command(flatten)]
        source: Source,
        #[arg(long)]
        evidence_store: Option<PathBuf>,
        #[arg(long, default_value = "nexus")]
        project: String,
        #[arg(long = "case")]
        case_id: String,
        /// Render the local draft. Review every field before approving its digest.
        #[arg(
            long,
            required_unless_present = "approve_digest",
            conflicts_with = "approve_digest"
        )]
        preview: bool,
        #[arg(long)]
        approve_digest: Option<String>,
    },
    /// Revision-bound collective memory (`09-COLLECTIVE-MEMORY.md`).
    Evidence {
        #[command(subcommand)]
        action: EvidenceAction,
    },
    /// Project-level bounded mission planner (`08-SWARM-INTELLIGENCE.md`).
    Plan {
        #[command(subcommand)]
        action: PlanAction,
    },
    /// Bounded contributor/harness session persistence and restart reconciliation.
    Session {
        #[command(subcommand)]
        action: SessionAction,
    },
}

#[derive(Subcommand)]
enum EvidenceAction {
    /// Record an observation bound to immutable commit/path/blob inputs.
    Record {
        #[arg(long, default_value = ".forgemesh/evidence.json")]
        store: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        id: String,
        #[arg(long)]
        claim: String,
        #[arg(long)]
        commit: String,
        #[arg(long = "path", required = true)]
        paths: Vec<String>,
        #[arg(long = "scope")]
        scope: Vec<String>,
        #[arg(long = "depends")]
        dependent_paths: Vec<String>,
        #[arg(long)]
        creator: String,
        #[arg(long)]
        method: String,
        #[arg(long)]
        outcome: String,
        #[arg(long, default_value = "public")]
        visibility: String,
        #[arg(long, default_value_t = 90)]
        retention_days: u32,
        #[arg(long)]
        repo: Option<PathBuf>,
    },
    /// Attach an independent or maintainer decision to a recorded observation.
    Decide {
        #[arg(long, default_value = ".forgemesh/evidence.json")]
        store: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        id: String,
        #[arg(long)]
        verdict: String,
        #[arg(long)]
        reason: String,
        #[arg(long)]
        reviewer: String,
        #[arg(long)]
        digest: String,
        #[arg(long)]
        issue_or_adr: Option<String>,
    },
    /// Query revision-bound evidence with staleness and ACL checks.
    Query {
        #[arg(long, default_value = ".forgemesh/evidence.json")]
        store: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(long = "allow-path")]
        allowed_paths: Vec<String>,
        #[arg(long)]
        include_private: bool,
        #[arg(long, default_value = "")]
        query: String,
    },
    /// Prune expired records or immediately withdraw an entry.
    Withdraw {
        #[arg(long, default_value = ".forgemesh/evidence.json")]
        store: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        id: Option<String>,
    },
}

#[derive(Subcommand)]
enum PlanAction {
    /// Generate 0 to 3 editable mission proposals from a single starting issue.
    ProposeIssue {
        #[arg(default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        issue: u64,
        #[arg(long, required_unless_present = "fetch_issue")]
        title: Option<String>,
        #[arg(long)]
        body: Option<String>,
        /// Read the open issue from the selected GitHub repository instead of supplying its text.
        #[arg(long, requires_all = ["repo", "paths"], conflicts_with_all = ["title", "body", "journal"])]
        fetch_issue: bool,
        #[arg(long)]
        base_ref: String,
        #[arg(long = "path")]
        paths: Vec<String>,
        #[arg(long)]
        evidence_store: Option<PathBuf>,
        #[arg(long)]
        journal: Option<PathBuf>,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long, default_value_t = 3)]
        max_missions: usize,
    },
    /// Apply a maintainer batch decision JSON file (accept/edit/dismiss).
    Apply {
        #[arg(default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        decision_file: PathBuf,
        #[arg(long)]
        journal: Option<PathBuf>,
        #[arg(long)]
        repo: Option<String>,
        /// Recheck the GitHub issue recorded in the reviewed draft before writing tasks.
        #[arg(long)]
        check_issue: bool,
    },
    /// Roll back an interrupted local mission admission.
    Recover {
        #[arg(default_value = ".")]
        root: PathBuf,
    },
    /// Emit up to 3 proactive recheck suggestions when reviewed evidence inputs changed.
    CheckDrift {
        #[arg(default_value = ".")]
        root: PathBuf,
        #[arg(long, default_value = ".forgemesh/evidence.json")]
        store: PathBuf,
        #[arg(long, default_value = ".forgemesh/drift.json")]
        drift_store: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        #[arg(long = "dismissed")]
        dismissed: Vec<String>,
        #[arg(long)]
        journal: Option<PathBuf>,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        queue_full: bool,
    },
    /// Persist dismissed drift suggestions so future checks stay silent on them.
    Dismiss {
        #[arg(long, default_value = ".forgemesh/drift.json")]
        drift_store: PathBuf,
        #[arg(long = "id")]
        ids: Vec<String>,
    },
}

#[derive(Subcommand)]
enum SessionAction {
    /// Start and persist a bounded harness session under owner-only permissions.
    Start {
        #[arg(long, default_value = ".forgemesh/session.json")]
        file: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        repo: String,
        #[arg(long)]
        actor: String,
        #[arg(long, default_value = "auto")]
        mode: String,
        #[arg(long = "scope")]
        scope: Vec<String>,
        /// Declare an optional resource confirmed during onboarding; grants no access.
        #[arg(long = "resource")]
        resources: Vec<String>,
        #[arg(long = "tool")]
        tools: Vec<String>,
        #[arg(long = "destination")]
        destinations: Vec<String>,
        #[arg(long)]
        max_actions: Option<u64>,
        /// Optional wall-clock allowance from session start, including time away.
        #[arg(long)]
        max_minutes: Option<u32>,
        /// Re-verify this invitation before allowing GitHub dispatches.
        #[arg(long, requires = "anchor")]
        registry: Option<String>,
        #[arg(long, requires = "registry")]
        anchor: Option<String>,
        #[arg(long, requires = "registry")]
        cache: Option<PathBuf>,
    },
    /// Inspect persisted session state without mutating budget or journal.
    Status {
        #[arg(long, default_value = ".forgemesh/session.json")]
        file: PathBuf,
    },
    /// Reconcile live/expired leases with the journal and select at most one next mission.
    Resume {
        #[arg(long, default_value = ".forgemesh/session.json")]
        file: PathBuf,
        #[command(flatten)]
        source: Source,
        #[arg(long = "capability")]
        capabilities: Vec<String>,
        #[arg(long = "execution")]
        executions: Vec<String>,
        #[arg(long)]
        revoked: bool,
        #[arg(long)]
        recover_quota: bool,
    },
    /// Reserve one action before the harness sends a GitHub command.
    Reserve(DispatchArgs),
    /// Reserve and send one authorized GitHub command without retrying the write.
    Dispatch(DispatchArgs),
    /// Reconcile a reserved dispatch with its authoritative coordinator decision.
    Settle {
        #[arg(long, default_value = ".forgemesh/session.json")]
        file: PathBuf,
        #[command(flatten)]
        source: Source,
        #[arg(long)]
        reservation: String,
        /// Recheck an unknown decision every 30 seconds for this long, without resending.
        #[arg(long, default_value_t = 0)]
        wait_seconds: u64,
    },
    /// Record an action receipt and enforce optional budget and destination bounds.
    RecordReceipt {
        #[arg(long, default_value = ".forgemesh/session.json")]
        file: PathBuf,
        #[arg(long)]
        action: String,
        #[arg(long)]
        task_id: String,
        #[arg(long = "scope")]
        scope: Vec<String>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(long)]
        reference: Option<String>,
        #[arg(long, default_value = "ok")]
        outcome: String,
        #[arg(long)]
        destination: Option<String>,
        #[arg(long)]
        tool: Option<String>,
    },
    /// Record an explicit manual stop, provider quota refusal, or revocation.
    Stop {
        #[arg(long, default_value = ".forgemesh/session.json")]
        file: PathBuf,
        #[arg(long, default_value = "manual")]
        reason: String,
        #[arg(long, default_value = "stopped by operator")]
        detail: String,
    },
}

#[derive(Args)]
struct DispatchArgs {
    #[arg(long, default_value = ".forgemesh/session.json")]
    file: PathBuf,
    #[command(flatten)]
    source: Source,
    #[arg(long = "capability")]
    capabilities: Vec<String>,
    #[arg(long = "execution")]
    executions: Vec<String>,
    #[arg(long)]
    issue: u64,
    #[arg(long)]
    tool: String,
    #[arg(long)]
    command: String,
    #[arg(long)]
    commit: Option<String>,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct Source {
    #[arg(long)]
    repo: Option<String>,
    #[arg(long)]
    journal: Option<PathBuf>,
}

fn read_journal(source: &Source) -> Result<Vec<Value>> {
    read_journal_target(source.journal.as_ref(), source.repo.as_deref())
}

fn read_session_journal(source: &Source, session: &session::SessionState) -> Result<Vec<Value>> {
    ensure!(
        source
            .repo
            .as_deref()
            .is_none_or(|repo| repo.eq_ignore_ascii_case(&session.repo)),
        "journal repository does not match session repository"
    );
    read_journal(source)
}

fn verify_session_dispatch(source: &Source, session: &session::SessionState) -> Result<()> {
    match &session.invitation {
        Some(invitation) => {
            ensure!(
                source.repo.is_some(),
                "verified dispatch requires the GitHub journal"
            );
            invitation.check(&session.project, &session.repo)
        }
        None => {
            ensure!(
                source.journal.is_some(),
                "GitHub dispatch requires a session started from a signed invitation"
            );
            Ok(())
        }
    }
}

fn dispatch_session_once(
    file: &std::path::Path,
    mut session: session::SessionState,
    request: session::Dispatch<'_>,
    state: &core::State,
    capabilities: &HashSet<String>,
    executions: &HashSet<String>,
    api: &GitHub,
) -> Result<Value> {
    ensure!(
        request.tool == "github.comment",
        "dispatch uses the github.comment tool"
    );
    let issue = request.issue;
    let grant = session.reserve_dispatch(request, state, capabilities, executions, Utc::now())?;
    api.check_user(&session.actor)?;
    session.check_dispatch_deadline(Utc::now())?;
    session.save(file)?;
    let delivery = if coordinator::Inbox::reply(api, issue, core::text(&grant["body"])).is_ok() {
        "posted"
    } else {
        "unknown"
    };
    Ok(json!({"version":1, "reservation": grant["reservation"], "delivery":delivery}))
}

fn session_capabilities(provided: Vec<String>) -> HashSet<String> {
    if provided.is_empty() {
        core::strings(&capabilities::detect()["tags"])
            .into_iter()
            .map(str::to_owned)
            .collect()
    } else {
        provided
            .into_iter()
            .filter(|c| !c.starts_with("resource:"))
            .collect()
    }
}

fn github_planning_issue(repo: &str, number: u64) -> Result<Value> {
    let token = std::env::var("GITHUB_TOKEN")
        .or_else(|_| std::env::var("GH_TOKEN"))
        .unwrap_or_default();
    GitHub::new("https://api.github.com", repo, token)?.planning_issue(number)
}

fn load_optional_state(
    journal: Option<&PathBuf>,
    repo: Option<&str>,
    now: core::Clock,
) -> Result<Option<core::State>> {
    if journal.is_none() && repo.is_none() {
        return Ok(None);
    }
    ensure!(
        !(journal.is_some() && repo.is_some()),
        "pass either --journal or --repo, not both"
    );
    let events = read_journal_target(journal, repo)?;
    Ok(Some(core::fold(&events, Some(now))?))
}

fn fetch_journal_from_urls(
    raw_url: &str,
    api_url: &str,
    repo: &str,
    token: Option<&str>,
) -> Result<Vec<Value>> {
    ensure!(valid_repo(repo), "repository must be OWNER/REPO");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .max_redirects(0)
        .build()
        .into();
    let token = token.map(str::trim).filter(|t| !t.is_empty());
    let mut response = if let Some(tok) = token {
        match agent
            .get(api_url)
            .header("Authorization", &format!("Bearer {tok}"))
            .header("Accept", "application/vnd.github.raw+json")
            .header("User-Agent", "forgemesh")
            .call()
        {
            Ok(response) => response,
            Err(ureq::Error::StatusCode(code @ (401 | 403 | 404))) => {
                bail!(
                    "could not access '{repo}' state branch 'forgemesh-state/journal.jsonl' (HTTP {code}): verify repository exists, coordinator has initialized 'forgemesh-state', and token permissions are valid"
                );
            }
            Err(e) => return Err(e).context("fetching swarm journal via GitHub API"),
        }
    } else {
        match agent.get(raw_url).call() {
            Ok(response) => response,
            Err(ureq::Error::StatusCode(404)) => {
                bail!(
                    "could not fetch '{repo}' state branch 'forgemesh-state/journal.jsonl' (HTTP 404): repository or state branch not found, or private repository requires GITHUB_TOKEN/GH_TOKEN"
                );
            }
            Err(e) => return Err(e).context("fetching swarm journal"),
        }
    };
    // shortcut: full replay is bounded to 32 MiB over HTTP; add checkpoints before journals reach this size.
    journal::parse(
        &response
            .body_mut()
            .with_config()
            .limit(32 * 1024 * 1024)
            .read_to_string()?,
    )
}

fn read_journal_target(journal: Option<&PathBuf>, repo: Option<&str>) -> Result<Vec<Value>> {
    if let Some(path) = journal {
        return journal::parse(
            &fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?,
        );
    }
    let repo = repo.context("--repo or --journal is required")?;
    ensure!(
        forgemesh::github::valid_repo(repo),
        "repository must be OWNER/REPO"
    );
    let token = std::env::var("GITHUB_TOKEN")
        .or_else(|_| std::env::var("GH_TOKEN"))
        .ok();
    fetch_journal_from_urls(
        &format!("https://raw.githubusercontent.com/{repo}/forgemesh-state/journal.jsonl"),
        &format!("https://api.github.com/repos/{repo}/contents/journal.jsonl?ref=forgemesh-state"),
        repo,
        token.as_deref(),
    )
}

fn run() -> Result<ExitCode> {
    let now = Utc::now();
    let value = match Cli::parse().command {
        Action::Verify {
            registry,
            anchor,
            swarm,
            cache,
        } => {
            let cache = cache
                .or_else(|| std::env::home_dir().map(|p| p.join(".cache/forgemesh/tuf-rust")))
                .context("home directory unavailable; supply --cache")?;
            let manifest = forgemesh::verify::verify(&registry, &anchor, &swarm, &cache)?;
            if forgemesh::verify::root_environment(&cache, &anchor).as_deref()
                == Some("development")
            {
                eprintln!(
                    "note: signed root has x-forgemesh.environment='development'; confirm test-registry consent with your human"
                );
            }
            manifest
        }
        Action::Capabilities => capabilities::detect(),
        Action::Resources { root } => json!(config::resources(&root)?),
        Action::Init {
            root,
            swarm,
            maintainer,
            nexus_ref,
            objective,
            codename,
        } => {
            let report = scaffold::init(
                &root,
                &swarm,
                &maintainer,
                &nexus_ref,
                &objective,
                codename.as_deref(),
            )?;
            println!("OK: swarm '{swarm}' scaffolded in {}", root.display());
            for path in &report.written {
                println!("  wrote {path}");
            }
            for path in &report.skipped {
                println!("  kept  {path}");
            }
            match report.task {
                Some(task) => println!(
                    "Edit {task} to describe the first documentation task, then run `forgemesh check-config {}`.",
                    root.display()
                ),
                None => println!(
                    "Existing tasks were kept; run `forgemesh check-config {}` after editing them.",
                    root.display()
                ),
            }
            return Ok(ExitCode::SUCCESS);
        }
        Action::CheckConfig { root } => {
            let (policy, tasks) = config::load(&root)?;
            println!(
                "OK: swarm '{}', {} task(s)",
                core::text(&policy["swarm"]),
                tasks.len()
            );
            return Ok(ExitCode::SUCCESS);
        }
        Action::Status { source, task } => {
            let state = core::fold(&read_journal(&source)?, Some(now))?.snapshot();
            match task {
                Some(id) => state["tasks"]
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| json!({"error": "unknown task"})),
                None => state,
            }
        }
        Action::Coordinate {
            repo,
            state_dir,
            config_root,
            full_scan,
        } => {
            let (policy, tasks) = config::load(&config_root)?;
            let api =
                std::env::var("GITHUB_API_URL").unwrap_or_else(|_| "https://api.github.com".into());
            let token = std::env::var("GITHUB_TOKEN").context("GITHUB_TOKEN is required")?;
            ensure!(!token.is_empty(), "GITHUB_TOKEN is required");
            coordinator::run(
                &GitHub::new(&api, &repo, token)?,
                &state_dir,
                &policy,
                &tasks,
                full_scan,
                now,
            )?
        }
        Action::Sandbox {
            image,
            source,
            limits,
            command,
        } => {
            let code = sandbox::execute(&image, &source, &command, &limits)?;
            return Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)));
        }
        Action::Attest {
            task_file,
            source,
            image,
            gpu,
            include_logs,
        } => {
            let report = sandbox::attest(&task_file, &source, image.as_deref(), gpu, include_logs)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(if report["predicate"]["passed"] == true {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
        Action::Next {
            source,
            actor,
            capabilities,
            resources,
            executions,
            no_execution,
            evidence_store,
            evidence_project,
            repo_root,
            commit,
        } => {
            let detected;
            let mut tags: HashSet<String> = if !capabilities.is_empty() {
                capabilities
                    .into_iter()
                    .filter(|c| !c.starts_with("resource:"))
                    .collect()
            } else if no_execution {
                HashSet::new()
            } else {
                detected = capabilities::detect();
                core::strings(&detected["tags"])
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            };
            for id in resources {
                ensure!(
                    config::valid_resource_id(&id),
                    "invalid resource identifier; pass an ID, not a path"
                );
                tags.insert(format!("resource:{id}"));
            }
            for mode in &executions {
                ensure!(
                    matches!(mode.as_str(), "none" | "container" | "native" | "isolated"),
                    "invalid execution mode '{mode}'; expected none, container, native, or isolated"
                );
            }
            let allowed_exec = if no_execution {
                HashSet::from(["none".to_owned()])
            } else {
                scheduler::allowed_executions(&tags, &executions)
            };
            let state = core::fold(&read_journal(&source)?, Some(now))?;
            let mut rec = scheduler::recommend_eligible(
                &state,
                &actor,
                &tags,
                &allowed_exec,
                &now.format("%Y-%m-%d").to_string(),
                |t| {
                    !no_execution
                        || t.raw["validation"]["commands"]
                            .as_array()
                            .is_none_or(|c| c.is_empty())
                },
            );
            if let Some(store_path) = evidence_store {
                let store = evidence::EvidenceStore::load(&store_path, &evidence_project)?;
                let target_commit = match (commit, repo_root.as_deref()) {
                    (Some(c), _) => Some(c),
                    (None, Some(root)) => std::process::Command::new("git")
                        .current_dir(root)
                        .args(["rev-parse", "--verify", "HEAD^{commit}"])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()),
                    (None, None) => None,
                };
                let mut hints = serde_json::Map::new();
                if let Some(tasks_obj) = rec["tasks"].as_object() {
                    for (tid, spec) in tasks_obj {
                        let allowed: Vec<String> = spec["files"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect();
                        let query = format!(
                            "{} {}",
                            spec["title"].as_str().unwrap_or(""),
                            spec["objective"].as_str().unwrap_or("")
                        );
                        if let Ok(hits) = evidence::query_evidence(
                            &store,
                            repo_root.as_deref(),
                            target_commit.as_deref(),
                            &allowed,
                            false,
                            &query,
                            now,
                        ) {
                            let relevant: Vec<Value> = hits
                                .into_iter()
                                .filter(|h| matches!(h.status, "current" | "disputed"))
                                .take(3)
                                .map(|h| {
                                    json!({
                                        "id": h.record.id,
                                        "status": h.status,
                                        "claim": h.record.claim,
                                        "outcome": h.record.outcome,
                                    })
                                })
                                .collect();
                            if !relevant.is_empty() {
                                hints.insert(tid.clone(), Value::Array(relevant));
                            }
                        }
                    }
                }
                rec["evidence_hints"] = Value::Object(hints);
            }
            rec
        }
        Action::Pilot { database, action } => {
            let mut buf = Vec::new();
            std::io::stdin().take(65_537).read_to_end(&mut buf)?;
            let ledger = pilot::Pilot::new(database);
            match pilot_cli::execute_action(&ledger, &action, &buf) {
                Ok(out) => {
                    println!("{}", serde_json::to_string(&out)?);
                    return Ok(ExitCode::SUCCESS);
                }
                Err(err) => {
                    println!(
                        "{}",
                        serde_json::to_string(&json!({
                            "error": err.code,
                            "message": err.message()
                        }))?
                    );
                    return Ok(ExitCode::FAILURE);
                }
            }
        }
        Action::PilotHttp { database, port } => {
            let server = pilot_http::HttpServer::bind(&database, port)
                .context("binding loopback participant API")?;
            println!("http://{}", server.addr());
            server.serve()?;
            return Ok(ExitCode::SUCCESS);
        }
        Action::PilotMcp { port, http } => {
            ensure!(port >= 1, "a loopback port is required");
            if let Some(http_port) = http {
                ensure!(http_port >= 1, "a loopback port is required");
                let bridge = pilot_mcp::McpHttpBridge::bind(port, http_port)
                    .context("binding loopback MCP HTTP bridge")?;
                println!("http://{}/mcp", bridge.addr());
                bridge.serve()?;
            } else {
                let token = std::env::var("NEXUS_PARTICIPANT_TOKEN").unwrap_or_default();
                // SAFETY: called at startup on the single-threaded CLI entry before spawning threads.
                unsafe { std::env::remove_var("NEXUS_PARTICIPANT_TOKEN") };
                let valid = Regex::new(r"\A[A-Za-z0-9_-]{43}\z").unwrap();
                ensure!(
                    valid.is_match(&token),
                    "a loopback port and NEXUS_PARTICIPANT_TOKEN are required"
                );
                pilot_mcp::serve_stdio(port, &token)?;
            }
            return Ok(ExitCode::SUCCESS);
        }
        Action::Dashboard { source } => {
            let state = core::fold(&read_journal(&source)?, Some(now))?.snapshot();
            dashboard::summarize(&state, now)?
        }
        Action::Overlap { source, files_map } => {
            let state = core::fold(&read_journal(&source)?, Some(now))?;
            let map: BTreeMap<String, Vec<String>> = match files_map {
                Some(path) => serde_json::from_slice(
                    &fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
                )?,
                None => BTreeMap::new(),
            };
            overlap::detect(&state, &map)
        }
        Action::ExportCases {
            source,
            evidence_store,
            project,
            case_id,
            preview: _,
            approve_digest,
        } => {
            let state = core::fold(&read_journal(&source)?, Some(now))?;
            let store = match evidence_store {
                Some(path) => Some(evidence::EvidenceStore::load(&path, &project)?),
                None => None,
            };
            cases::export_public_cases(
                &state,
                store.as_ref(),
                &case_id,
                approve_digest.as_deref(),
                now,
            )?
        }
        Action::Evidence { action } => match action {
            EvidenceAction::Record {
                store: path,
                project,
                id,
                claim,
                commit,
                paths,
                scope,
                dependent_paths,
                creator,
                method,
                outcome,
                visibility,
                retention_days,
                repo,
            } => {
                let mut store = evidence::EvidenceStore::load(&path, &project)?;
                let rec = evidence::record_observation(
                    &mut store,
                    repo.as_deref(),
                    &id,
                    &claim,
                    scope,
                    &commit,
                    paths,
                    dependent_paths,
                    &creator,
                    &method,
                    &outcome,
                    &visibility,
                    retention_days,
                    now,
                )?;
                store.save(&path)?;
                serde_json::to_value(rec)?
            }
            EvidenceAction::Decide {
                store: path,
                project,
                id,
                verdict,
                reason,
                reviewer,
                digest,
                issue_or_adr,
            } => {
                let mut store = evidence::EvidenceStore::load(&path, &project)?;
                let rec = evidence::decide_observation(
                    &mut store,
                    &id,
                    &verdict,
                    &reason,
                    &reviewer,
                    &digest,
                    issue_or_adr,
                    now,
                )?;
                store.save(&path)?;
                serde_json::to_value(rec)?
            }
            EvidenceAction::Query {
                store: path,
                project,
                repo,
                commit,
                allowed_paths,
                include_private,
                query,
            } => {
                let store = evidence::EvidenceStore::load(&path, &project)?;
                let hits = evidence::query_evidence(
                    &store,
                    repo.as_deref(),
                    commit.as_deref(),
                    &allowed_paths,
                    include_private,
                    &query,
                    now,
                )?;
                serde_json::to_value(hits)?
            }
            EvidenceAction::Withdraw {
                store: path,
                project,
                id,
            } => {
                let mut store = evidence::EvidenceStore::load(&path, &project)?;
                let summary = evidence::prune_or_withdraw(&mut store, id.as_deref(), now);
                store.save(&path)?;
                summary
            }
        },
        Action::Plan { action } => match action {
            PlanAction::ProposeIssue {
                root,
                issue,
                title,
                body,
                fetch_issue,
                base_ref,
                paths,
                evidence_store,
                journal,
                repo,
                max_missions,
            } => {
                let (policy, _) = config::load(&root)?;
                let project = core::text(&policy["swarm"]).to_owned();
                let store = match evidence_store {
                    Some(path) => Some(evidence::EvidenceStore::load(&path, &project)?),
                    None => None,
                };
                let issue_snapshot = if fetch_issue {
                    let repo = repo.as_deref().context("--fetch-issue requires --repo")?;
                    planner::check_github_origin(&root, repo)?;
                    let base = planner::resolve_commit(&root, &base_ref)?;
                    let snapshot = github_planning_issue(repo, issue)?;
                    let source = planner::IssueSource {
                        repository: repo.to_owned(),
                        number: issue,
                        url: core::text(&snapshot["html_url"]).to_owned(),
                        updated_at: core::text(&snapshot["updated_at"]).to_owned(),
                        base_ref: base,
                        allowed_paths: paths.clone(),
                    };
                    source.check_paths()?;
                    Some((source, snapshot))
                } else {
                    None
                };
                let (title, body, base) = match &issue_snapshot {
                    Some((source, snapshot)) => (
                        core::text(&snapshot["title"]),
                        core::text(&snapshot["body"]),
                        source.base_ref.as_str(),
                    ),
                    None => (
                        title.as_deref().context("--title is required")?,
                        body.as_deref().unwrap_or(""),
                        base_ref.as_str(),
                    ),
                };
                let state = load_optional_state(journal.as_ref(), repo.as_deref(), now)?;
                let mut draft = planner::propose_from_issue_with_state(
                    &root,
                    issue,
                    title,
                    body,
                    base,
                    &paths,
                    store.as_ref(),
                    state.as_ref(),
                    max_missions,
                )?;
                if let Some((source, _)) = issue_snapshot {
                    draft["issue_source"] = serde_json::to_value(source)?;
                }
                draft
            }
            PlanAction::Apply {
                root,
                decision_file,
                journal,
                mut repo,
                check_issue,
            } => {
                let reviewed: Value = serde_json::from_slice(
                    &fs::read(&decision_file)
                        .with_context(|| format!("reading {}", decision_file.display()))?,
                )?;
                ensure!(
                    reviewed.get("accept").is_some() || reviewed.get("dismiss").is_some(),
                    "decision requires an explicit accept or dismiss list"
                );
                let issue_source = reviewed
                    .get("issue_source")
                    .cloned()
                    .map(serde_json::from_value::<planner::IssueSource>)
                    .transpose()?;
                let decision: planner::BatchDecision = serde_json::from_value(reviewed)?;
                if check_issue {
                    ensure!(
                        issue_source.is_some(),
                        "--check-issue requires the reviewed issue_source"
                    );
                }
                if let Some(source) = issue_source {
                    ensure!(
                        journal.is_none(),
                        "reviewed GitHub issue requires the current GitHub journal, not --journal"
                    );
                    ensure!(
                        repo.as_deref()
                            .is_none_or(|repo| repo.eq_ignore_ascii_case(&source.repository)),
                        "reviewed issue belongs to a different repository"
                    );
                    planner::check_github_origin(&root, &source.repository)?;
                    source.check_missions(&decision.accept)?;
                    let current = github_planning_issue(&source.repository, source.number)?;
                    source.check_snapshot(&current)?;
                    repo = Some(source.repository);
                }
                let state = load_optional_state(journal.as_ref(), repo.as_deref(), now)?;
                planner::apply_batch_with_state(&root, &decision, state.as_ref())?
            }
            PlanAction::Recover { root } => planner::recover_batch(&root)?,
            PlanAction::CheckDrift {
                root,
                store: path,
                drift_store,
                project,
                from,
                to,
                dismissed,
                journal,
                repo,
                queue_full,
            } => {
                let store = evidence::EvidenceStore::load(&path, &project)?;
                let mut persistent_drift = planner::DriftStore::load(&drift_store)?;
                for item in dismissed {
                    persistent_drift.dismiss(&item);
                }
                let state = load_optional_state(journal.as_ref(), repo.as_deref(), now)?;
                let out = planner::check_drift_with_store(
                    &root,
                    &store,
                    &mut persistent_drift,
                    &from,
                    &to,
                    state.as_ref(),
                    queue_full,
                )?;
                persistent_drift.save(&drift_store)?;
                out
            }
            PlanAction::Dismiss { drift_store, ids } => {
                let mut persistent_drift = planner::DriftStore::load(&drift_store)?;
                for id in &ids {
                    persistent_drift.dismiss(id);
                }
                persistent_drift.save(&drift_store)?;
                json!({
                    "drift_store": drift_store,
                    "dismissed_count": persistent_drift.dismissed.len(),
                    "pending_count": persistent_drift.pending.len(),
                })
            }
        },
        Action::Session { action } => match action {
            SessionAction::Start {
                file,
                project,
                repo,
                actor,
                mode,
                scope,
                resources,
                tools,
                destinations,
                max_actions,
                max_minutes,
                registry,
                anchor,
                cache,
            } => {
                let mut state = session::SessionState::start(
                    session::SessionConfig {
                        project,
                        repo,
                        scope,
                        resources,
                        actor,
                        mode,
                        allowed_tools: tools,
                        allowed_destinations: destinations,
                        max_actions,
                        max_minutes,
                    },
                    now,
                )?;
                if let Some(registry) = registry {
                    let invitation = session::Invitation {
                        registry,
                        anchor: anchor.context("missing invitation anchor")?,
                        cache: cache
                            .or_else(|| {
                                std::env::home_dir().map(|p| p.join(".cache/forgemesh/tuf-rust"))
                            })
                            .context("home directory unavailable; supply --cache")?,
                    };
                    invitation.check(&state.project, &state.repo)?;
                    state.invitation = Some(invitation);
                }
                state.create(&file)?;
                serde_json::to_value(&state)?
            }
            SessionAction::Status { file } => {
                let state = session::SessionState::load(&file)?;
                serde_json::to_value(&state)?
            }
            SessionAction::Resume {
                file,
                source,
                capabilities,
                executions,
                revoked,
                recover_quota,
            } => {
                let _lock = session::SessionState::lock(&file)?;
                let mut sess = session::SessionState::load(&file)?;
                if !revoked
                    && !sess.revoked
                    && let Some(invitation) = &sess.invitation
                {
                    invitation.check(&sess.project, &sess.repo)?;
                }
                let events = read_session_journal(&source, &sess)?;
                let state = core::fold(&events, Some(now))?;
                let caps = session_capabilities(capabilities);
                let allowed_execs = scheduler::allowed_executions(&caps, &executions);
                let decision = sess.reconcile_and_plan(
                    &state,
                    &caps,
                    &allowed_execs,
                    revoked,
                    recover_quota,
                    now,
                )?;
                sess.save(&file)?;
                json!({
                    "session": sess,
                    "decision": decision,
                })
            }
            action @ (SessionAction::Reserve(_) | SessionAction::Dispatch(_)) => {
                let send = matches!(action, SessionAction::Dispatch(_));
                let (SessionAction::Reserve(args) | SessionAction::Dispatch(args)) = action else {
                    unreachable!();
                };
                let DispatchArgs {
                    file,
                    source,
                    capabilities,
                    executions,
                    issue,
                    tool,
                    command,
                    commit,
                } = args;
                ensure!(
                    !send || source.repo.is_some(),
                    "dispatch requires --repo and a signed invitation"
                );
                let _lock = session::SessionState::lock(&file)?;
                let mut sess = session::SessionState::load(&file)?;
                verify_session_dispatch(&source, &sess)?;
                let events = read_session_journal(&source, &sess)?;
                let state = core::fold(&events, Some(now))?;
                let caps = session_capabilities(capabilities);
                let allowed = scheduler::allowed_executions(&caps, &executions);
                let request = session::Dispatch {
                    issue,
                    tool: &tool,
                    command: &command,
                    commit: commit.as_deref(),
                };
                if send {
                    let token = std::env::var("GITHUB_TOKEN")
                        .or_else(|_| std::env::var("GH_TOKEN"))
                        .context("dispatch requires an authorized GitHub credential")?;
                    ensure!(
                        !token.trim().is_empty(),
                        "dispatch requires an authorized GitHub credential"
                    );
                    let api = GitHub::new("https://api.github.com", &sess.repo, token)?;
                    dispatch_session_once(&file, sess, request, &state, &caps, &allowed, &api)?
                } else {
                    let grant = sess.reserve_dispatch(request, &state, &caps, &allowed, now)?;
                    sess.save(&file)?;
                    grant
                }
            }
            SessionAction::Settle {
                file,
                source,
                reservation,
                wait_seconds,
            } => {
                let start = std::time::Instant::now();
                let wait = Duration::from_secs(wait_seconds);
                loop {
                    let lock = session::SessionState::lock(&file)?;
                    let mut sess = session::SessionState::load(&file)?;
                    ensure!(
                        sess.invitation.is_none() || source.repo.is_some(),
                        "verified dispatch requires the GitHub journal"
                    );
                    let events = read_session_journal(&source, &sess)?;
                    let now = Utc::now();
                    let state = core::fold(&events, Some(now))?;
                    let receipt = sess.settle_dispatch(&reservation, &events, &state, now)?;
                    if receipt.state != "unknown" {
                        sess.save(&file)?;
                        break serde_json::to_value(receipt)?;
                    }
                    let remaining = wait.saturating_sub(start.elapsed());
                    if remaining.is_zero()
                        || state.policy.paused
                        || sess.status != session::SessionStatus::Active
                        || sess.check_dispatch_deadline(now).is_err()
                    {
                        break serde_json::to_value(receipt)?;
                    }
                    // Stop and recovery must be able to acquire the session between reads.
                    drop(lock);
                    std::thread::sleep(remaining.min(Duration::from_secs(30)));
                }
            }
            SessionAction::RecordReceipt {
                file,
                action,
                task_id,
                scope,
                commit,
                reference,
                outcome,
                destination,
                tool,
            } => {
                let _lock = session::SessionState::lock(&file)?;
                let mut sess = session::SessionState::load(&file)?;
                sess.record_receipt(
                    session::SessionReceipt {
                        action,
                        task_id,
                        scope,
                        commit,
                        reference,
                        at: core::time(now),
                        outcome,
                    },
                    destination.as_deref(),
                    tool.as_deref(),
                    now,
                )?;
                sess.save(&file)?;
                serde_json::to_value(&sess)?
            }
            SessionAction::Stop {
                file,
                reason,
                detail,
            } => {
                let _lock = session::SessionState::lock(&file)?;
                let mut sess = session::SessionState::load(&file)?;
                match reason.as_str() {
                    "manual" => sess.stop_manual(&detail, now),
                    "quota" => sess.record_quota_refusal(&detail, now),
                    "revoked" => sess.revoke(&detail, now),
                    other => {
                        bail!("unsupported stop reason `{other}` (use manual, quota, or revoked)")
                    }
                }
                sess.save(&file)?;
                serde_json::to_value(&sess)?
            }
        },
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod journal_fetch_tests {
    use super::fetch_journal_from_urls;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    fn serve_once(status: &str, body: &'static str) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status_line = status.to_owned();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    if line == "\r\n" {
                        break;
                    }
                    line.clear();
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn http_404_never_masquerades_as_empty_journal() {
        let (base, h) = serve_once("404 Not Found", "Not Found");
        let err = fetch_journal_from_urls(
            &format!("{base}/raw"),
            &format!("{base}/api"),
            "owner/missing",
            None,
        )
        .unwrap_err();
        h.join().unwrap();
        assert!(format!("{err:#}").contains("HTTP 404"));
    }

    #[test]
    fn http_403_with_token_fails_closed() {
        let (base, h) = serve_once("403 Forbidden", "Forbidden");
        let err = fetch_journal_from_urls(
            &format!("{base}/raw"),
            &format!("{base}/api"),
            "owner/private",
            Some("secret-token"),
        )
        .unwrap_err();
        h.join().unwrap();
        assert!(format!("{err:#}").contains("HTTP 403"));
    }

    #[test]
    fn verified_empty_200_journal_returns_empty_vec() {
        let (base, h) = serve_once("200 OK", "");
        let events = fetch_journal_from_urls(
            &format!("{base}/raw"),
            &format!("{base}/api"),
            "owner/empty",
            Some("secret-token"),
        )
        .unwrap();
        h.join().unwrap();
        assert!(events.is_empty());
    }

    #[test]
    fn session_dispatch_reserves_before_post_and_parks_after_lost_reply() {
        use super::{GitHub, core, dispatch_session_once, json, session};
        use std::{collections::HashSet, io::Read};

        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("session.json");
        let now = chrono::Utc::now();
        let at = core::time(now);
        let events = vec![
            json!({"id":"p","kind":"policy","actor":"@system","time":at,"policy":{"swarm":"demo"}}),
            json!({"id":"t","kind":"task","actor":"@system","time":at,"task":{
                "id":"DOC-0001","swarm":"demo","title":"Read guide","type":"documentation",
                "objective":"Review guide","risk":"low","priority":1,"files":["docs/guide.md"],"execution":"none"
            }}),
        ];
        let state = core::fold(&events, Some(now)).unwrap();
        let session = session::SessionState::start(
            session::SessionConfig {
                project: "demo".into(),
                repo: "owner/repo".into(),
                scope: vec!["docs/**".into()],
                actor: "alice".into(),
                mode: "develop".into(),
                max_actions: Some(1),
                max_minutes: None,
                resources: vec![],
                allowed_tools: vec!["github.comment".into()],
                allowed_destinations: vec![
                    "https://api.github.com/repos/owner/repo/issues/42/comments".into(),
                ],
            },
            now,
        )
        .unwrap();
        session.create(&file).unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = GitHub::new(
            &format!("http://{}", server.local_addr().unwrap()),
            "owner/repo",
            String::new(),
        )
        .unwrap();
        let request = || session::Dispatch {
            issue: 42,
            tool: "github.comment",
            command: "/fm claim DOC-0001",
            commit: None,
        };
        let capabilities = HashSet::new();
        let executions = HashSet::from(["none".into()]);
        thread::scope(|scope| {
            let server = &server;
            let file = &file;
            let listener = scope.spawn(|| {
                for login in ["different-actor", "Alice"] {
                    let (mut stream, _) = server.accept().unwrap();
                    let mut reader = BufReader::new(&stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    assert!(line.starts_with("GET /user "));
                    let body = json!({"login":login,"type":"User"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with("POST /repos/owner/repo/issues/42/comments "));
                let mut length = 0;
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let disk =
                    serde_json::to_value(session::SessionState::load(file).unwrap()).unwrap();
                assert_eq!(disk["actions_used"], 1);
                let id = disk["pending_dispatch"]["reservation"].as_str().unwrap();
                assert_eq!(
                    body,
                    json!({"body":format!("/fm claim DOC-0001\n<!-- fm-session:{id} -->")})
                );
                // Close after receiving the body, without returning any response.
            });
            let dispatch = || {
                dispatch_session_once(
                    file,
                    session::SessionState::load(file).unwrap(),
                    request(),
                    &state,
                    &capabilities,
                    &executions,
                    &api,
                )
            };
            assert!(dispatch().is_err());
            assert_eq!(session::SessionState::load(file).unwrap().actions_used, 0);
            let sent = dispatch().unwrap();
            listener.join().unwrap();
            assert_eq!(sent["delivery"], "unknown");
            assert!(dispatch().is_err());
            server.set_nonblocking(true).unwrap();
            assert_eq!(
                server.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        });
    }
}
