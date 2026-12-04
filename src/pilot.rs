//! Project-local SQLite authority for the bounded Nexus intake ledger.
//!
//! Enforces single-writer short transactions (`BEGIN IMMEDIATE`), bounded actors/tasks/attempts,
//! owner-independent review, separate maintainer authorization, isolated dispatch grants,
//! clock-regression protection, and `(project_id, actor_id, request_id)` client deduplication.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use regex::Regex;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::OpenOptions,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub const MAX_TASKS: usize = 32;
pub const MAX_ACTORS: usize = 32;
pub const MAX_ATTEMPTS: i64 = 8;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    repository TEXT NOT NULL,
    active_limit INTEGER NOT NULL,
    lease_seconds INTEGER NOT NULL,
    publication_limit INTEGER NOT NULL,
    stopped INTEGER NOT NULL DEFAULT 0,
    last_clock INTEGER NOT NULL DEFAULT 0,
    clock_halted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS actors (
    id TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    role TEXT NOT NULL,
    credential TEXT UNIQUE NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    issue INTEGER UNIQUE NOT NULL,
    base TEXT NOT NULL,
    title TEXT NOT NULL,
    actor TEXT REFERENCES actors(id),
    expires INTEGER,
    attempt INTEGER NOT NULL DEFAULT 0,
    digest TEXT,
    report TEXT,
    reviewer TEXT REFERENCES actors(id),
    verdict TEXT,
    evidence TEXT,
    paths TEXT NOT NULL DEFAULT '[]',
    kind TEXT NOT NULL DEFAULT 'report',
    checked TEXT
);
CREATE TABLE IF NOT EXISTS audit (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    event TEXT NOT NULL,
    actor TEXT,
    task TEXT,
    details TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS publications (
    task TEXT PRIMARY KEY REFERENCES tasks(id),
    marker TEXT UNIQUE NOT NULL,
    approver TEXT NOT NULL REFERENCES actors(id),
    started INTEGER NOT NULL DEFAULT 0,
    receipt INTEGER UNIQUE
);
CREATE TABLE IF NOT EXISTS request_receipts (
    project_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    request_id TEXT NOT NULL,
    payload_digest TEXT NOT NULL,
    response_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (project_id, actor_id, request_id)
);
";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PilotError {
    pub code: &'static str,
}

impl PilotError {
    pub const fn new(code: &'static str) -> Self {
        Self { code }
    }

    pub fn message(&self) -> &'static str {
        match self.code {
            "capacity" => "Queue or review slots are currently full; wait without consuming quota.",
            "busy" => "Another participant holds an active lease on this task.",
            "stale_lease" => {
                "Your lease expired or was superseded; discover and claim again if open."
            }
            "stale_digest" => "Submitted digest no longer matches the current candidate.",
            "clock_regression" => {
                "System clock moved backwards; operator resolve-clock is required."
            }
            "attempt_limit" => {
                "Maximum lease attempts reached; escalate to the project maintainer."
            }
            "independence" => "Reviewers must be independent from the contributor who submitted.",
            "unauthorized" => "Valid bearer token required for this local pilot role.",
            "stopped" => "This pilot ledger is stopped by the maintainer.",
            "not_checked" => "Patch must pass isolated check-patch verification before review.",
            "withdrawn" => "Author was revoked or contribution withdrawn.",
            "conflict" => "State conflict with an existing submission, review, or idempotency key.",
            _ => self.code,
        }
    }
}

impl fmt::Display for PilotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)
    }
}

impl std::error::Error for PilotError {}

impl From<rusqlite::Error> for PilotError {
    fn from(_: rusqlite::Error) -> Self {
        Self::new("storage_unavailable")
    }
}

pub type PilotResult<T> = std::result::Result<T, PilotError>;

pub type ClockFn = Box<dyn Fn() -> i64 + Send + Sync>;

struct SettingsRow {
    repository: String,
    active_limit: i64,
    lease_seconds: i64,
    publication_limit: i64,
    stopped: bool,
    last_clock: i64,
    clock_halted: bool,
}

struct TaskRecord {
    issue: i64,
    base: String,
    title: String,
    actor: Option<String>,
    expires: Option<i64>,
    attempt: i64,
    digest: Option<String>,
    report: Option<String>,
    reviewer: Option<String>,
    verdict: Option<String>,
    evidence: Option<String>,
    paths_raw: String,
    kind: String,
    checked_raw: Option<String>,
}

pub struct Pilot {
    path: PathBuf,
    clock: ClockFn,
}

impl Pilot {
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            clock: Box::new(|| Utc::now().timestamp()),
        }
    }

    pub fn with_clock(path: impl AsRef<Path>, clock: ClockFn) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            clock,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    fn open(&self, write: bool) -> PilotResult<Connection> {
        if !self.path.is_file() {
            return Err(PilotError::new("not_initialized"));
        }
        let flags = if write {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
        };
        let conn = Connection::open_with_flags(&self.path, flags)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(conn)
    }

    fn record_event(
        tx: &rusqlite::Transaction<'_>,
        at: i64,
        event: &str,
        actor: Option<&str>,
        task: Option<&str>,
        details: Value,
    ) -> PilotResult<()> {
        let encoded = canonical_json(&details);
        tx.execute(
            "INSERT INTO audit(at, event, actor, task, details) VALUES(?, ?, ?, ?, ?)",
            params![at, event, actor, task, encoded],
        )?;
        Ok(())
    }

    fn load_settings(conn: &Connection, allow_stopped: bool) -> PilotResult<SettingsRow> {
        let mut has_last_clock = false;
        let mut has_clock_halted = false;
        {
            let mut stmt = conn.prepare("PRAGMA table_info(settings)")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(1)?;
                if name == "last_clock" {
                    has_last_clock = true;
                } else if name == "clock_halted" {
                    has_clock_halted = true;
                }
            }
        }
        let sql = match (has_last_clock, has_clock_halted) {
            (true, true) => {
                "SELECT repository, active_limit, lease_seconds, publication_limit, stopped, last_clock, clock_halted FROM settings"
            }
            (true, false) => {
                "SELECT repository, active_limit, lease_seconds, publication_limit, stopped, last_clock, 0 FROM settings"
            }
            (false, _) => {
                "SELECT repository, active_limit, lease_seconds, publication_limit, stopped, 0, 0 FROM settings"
            }
        };
        let row = conn
            .query_row(sql, [], |r| {
                Ok(SettingsRow {
                    repository: r.get(0)?,
                    active_limit: r.get(1)?,
                    lease_seconds: r.get(2)?,
                    publication_limit: r.get(3)?,
                    stopped: r.get::<_, i64>(4)? != 0,
                    last_clock: r.get(5)?,
                    clock_halted: r.get::<_, i64>(6)? != 0,
                })
            })
            .optional()?
            .ok_or_else(|| PilotError::new("not_initialized"))?;
        if row.stopped && !allow_stopped {
            return Err(PilotError::new("stopped"));
        }
        Ok(row)
    }

    fn load_task(conn: &Connection, task: &str) -> PilotResult<TaskRecord> {
        conn.query_row(
            "SELECT issue, base, title, actor, expires, attempt, digest, report,
                    reviewer, verdict, evidence, paths, kind, checked
             FROM tasks WHERE id=?",
            [task],
            |r| {
                Ok(TaskRecord {
                    issue: r.get(0)?,
                    base: r.get(1)?,
                    title: r.get(2)?,
                    actor: r.get(3)?,
                    expires: r.get(4)?,
                    attempt: r.get(5)?,
                    digest: r.get(6)?,
                    report: r.get(7)?,
                    reviewer: r.get(8)?,
                    verdict: r.get(9)?,
                    evidence: r.get(10)?,
                    paths_raw: r.get(11)?,
                    kind: r.get(12)?,
                    checked_raw: r.get(13)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| PilotError::new("unknown_task"))
    }

    /// Detect clock regression on write-side lease operations and advance `last_clock`.
    /// Returns `Ok(false)` when a regression is newly recorded so the caller can commit the halt.
    fn guard_clock(tx: &rusqlite::Transaction<'_>, now: i64) -> PilotResult<bool> {
        let mut has_clock_cols = false;
        {
            let mut stmt = tx.prepare("PRAGMA table_info(settings)")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                if row.get::<_, String>(1)? == "clock_halted" {
                    has_clock_cols = true;
                    break;
                }
            }
        }
        if !has_clock_cols {
            return Ok(true);
        }
        let (last_clock, halted): (i64, bool) =
            tx.query_row("SELECT last_clock, clock_halted FROM settings", [], |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))
            })?;
        if halted {
            return Err(PilotError::new("clock_regression"));
        }
        if now < last_clock {
            tx.execute("UPDATE settings SET clock_halted=1", [])?;
            Self::record_event(
                tx,
                now,
                "clock_regression",
                None,
                None,
                json!({"observed": now, "last_clock": last_clock}),
            )?;
            return Ok(false);
        }
        if now > last_clock {
            tx.execute("UPDATE settings SET last_clock=? WHERE singleton=1", [now])?;
        }
        Ok(true)
    }

    fn actor(
        conn: &Connection,
        token: &str,
        role: Option<&str>,
    ) -> PilotResult<(String, String, String)> {
        static TOKEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\A[a-zA-Z0-9_-]{43}\z").unwrap());
        if !TOKEN.is_match(token) {
            return Err(PilotError::new("unauthorized"));
        }
        let digest = sha256_hex(token.as_bytes());
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT id, owner, role FROM actors WHERE credential=? AND revoked=0",
                [digest],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some(actor) = row else {
            return Err(PilotError::new("unauthorized"));
        };
        if let Some(expected) = role
            && actor.2 != expected
        {
            return Err(PilotError::new("unauthorized"));
        }
        Ok(actor)
    }

    fn check_active(conn: &Connection, actors: &[&str]) -> PilotResult<()> {
        for actor in actors {
            let found: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM actors WHERE id=? AND revoked=0",
                    [actor],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_none() {
                return Err(PilotError::new("withdrawn"));
            }
        }
        Ok(())
    }

    pub fn initialize(
        &self,
        repository: &str,
        active_limit: i64,
        lease_seconds: i64,
        publication_limit: i64,
    ) -> PilotResult<()> {
        static REPO: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9-]{0,38}/[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}\z")
                .unwrap()
        });
        if !REPO.is_match(repository)
            || !(0..=MAX_TASKS as i64).contains(&active_limit)
            || !(1..=86_400).contains(&lease_seconds)
            || !(0..=MAX_TASKS as i64).contains(&publication_limit)
        {
            return Err(PilotError::new("invalid_input"));
        }
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&self.path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(PilotError::new("already_initialized"));
            }
            Err(_) => return Err(PilotError::new("storage_unavailable")),
        }
        let mut conn = Connection::open(&self.path)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA)?;
        let repo_lower = repository.to_ascii_lowercase();
        let now = self.now();
        tx.execute(
            "INSERT INTO settings(singleton, repository, active_limit, lease_seconds, publication_limit, stopped, last_clock, clock_halted)
             VALUES (1, ?, ?, ?, ?, 0, ?, 0)",
            params![repo_lower, active_limit, lease_seconds, publication_limit, now],
        )?;
        Self::record_event(
            &tx,
            now,
            "initialized",
            None,
            None,
            json!({
                "repository": repo_lower,
                "active_limit": active_limit,
                "lease_seconds": lease_seconds,
                "publication_limit": publication_limit,
            }),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn upgrade(&self) -> PilotResult<()> {
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (table, col, ddl) in [
            ("tasks", "paths", "TEXT NOT NULL DEFAULT '[]'"),
            ("tasks", "kind", "TEXT NOT NULL DEFAULT 'report'"),
            ("tasks", "checked", "TEXT"),
            ("settings", "last_clock", "INTEGER NOT NULL DEFAULT 0"),
            ("settings", "clock_halted", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let mut exists = false;
            {
                let mut stmt = tx.prepare(&format!("PRAGMA table_info({table})"))?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    if row.get::<_, String>(1)? == col {
                        exists = true;
                        break;
                    }
                }
            }
            if !exists {
                tx.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {ddl}"), [])?;
                Self::record_event(
                    &tx,
                    now,
                    "upgraded",
                    None,
                    None,
                    json!({"added": format!("{table}.{col}")}),
                )?;
            }
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS request_receipts (
                project_id TEXT NOT NULL,
                actor_id TEXT NOT NULL,
                request_id TEXT NOT NULL,
                payload_digest TEXT NOT NULL,
                response_json TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (project_id, actor_id, request_id)
            );",
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Operator action: clear `clock_halted` once system time has caught up past `last_clock`.
    pub fn resolve_clock(&self, token: &str) -> PilotResult<Value> {
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let maintainer = Self::actor(&tx, token, Some("maintainer"))?;
        let settings = Self::load_settings(&tx, true)?;
        if now < settings.last_clock {
            return Err(PilotError::new("clock_regression"));
        }
        if settings.clock_halted {
            tx.execute(
                "UPDATE settings SET clock_halted=0, last_clock=? WHERE singleton=1",
                [now],
            )?;
            Self::record_event(
                &tx,
                now,
                "clock_resolved",
                Some(&maintainer.0),
                None,
                json!({"clock": now, "previous": settings.last_clock}),
            )?;
        }
        tx.commit()?;
        Ok(json!({"clock": now, "last_clock": settings.last_clock, "halted": false}))
    }

    pub fn enroll(&self, actor: &str, owner: &str, role: &str) -> PilotResult<String> {
        valid_id(actor)?;
        valid_id(owner)?;
        if !matches!(
            role,
            "contributor" | "reviewer" | "maintainer" | "publisher"
        ) {
            return Err(PilotError::new("invalid_input"));
        }
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let count: i64 = tx.query_row("SELECT count(*) FROM actors", [], |r| r.get(0))?;
        if count >= MAX_ACTORS as i64 {
            return Err(PilotError::new("capacity"));
        }
        let token = random_token()?;
        let digest = sha256_hex(token.as_bytes());
        let rows = tx.execute(
            "INSERT OR IGNORE INTO actors(id, owner, role, credential) VALUES (?, ?, ?, ?)",
            params![actor, owner, role, digest],
        )?;
        if rows == 0 {
            return Err(PilotError::new("conflict"));
        }
        Self::record_event(
            &tx,
            now,
            "enrolled",
            Some(actor),
            None,
            json!({"owner": owner, "role": role}),
        )?;
        tx.commit()?;
        Ok(token)
    }

    pub fn add_task(
        &self,
        task: &str,
        issue: i64,
        base: &str,
        title: &str,
        paths: &[String],
        kind: &str,
    ) -> PilotResult<()> {
        valid_id(task)?;
        valid_sha1(base)?;
        valid_text(title, 256)?;
        if !valid_paths(paths, 16)
            || !matches!(kind, "report" | "patch")
            || (kind == "patch" && paths.is_empty())
            || !(1..=i64::from(i32::MAX)).contains(&issue)
        {
            return Err(PilotError::new("invalid_input"));
        }
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let count: i64 = tx.query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))?;
        if count >= MAX_TASKS as i64 {
            return Err(PilotError::new("capacity"));
        }
        let paths_json =
            serde_json::to_string(paths).map_err(|_| PilotError::new("invalid_input"))?;
        let rows = tx.execute(
            "INSERT OR IGNORE INTO tasks(id, issue, base, title, paths, kind) VALUES (?, ?, ?, ?, ?, ?)",
            params![task, issue, base, title, paths_json, kind],
        )?;
        if rows == 0 {
            return Err(PilotError::new("conflict"));
        }
        Self::record_event(
            &tx,
            now,
            "task_added",
            None,
            Some(task),
            json!({"issue": issue, "base": base, "paths": paths, "kind": kind}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn discover(&self, token: &str) -> PilotResult<Value> {
        let conn = self.open(false)?;
        let (actor_id, owner, role) = Self::actor(&conn, token, None)?;
        let settings = Self::load_settings(&conn, false)?;
        let now = self.now();
        if settings.clock_halted || now < settings.last_clock {
            return Err(PilotError::new("clock_regression"));
        }
        let mut tasks = vec![];
        let mut held = vec![];
        if role == "contributor" {
            let mut hstmt = conn.prepare(
                "SELECT id, issue, base, title, paths, kind, attempt, expires FROM tasks
                 WHERE actor = ? AND digest IS NULL AND expires > ?
                 ORDER BY id",
            )?;
            let mut hrows = hstmt.query(params![actor_id, now])?;
            while let Some(r) = hrows.next()? {
                let paths: Value =
                    serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_else(|_| json!([]));
                held.push(json!({
                    "id": r.get::<_, String>(0)?,
                    "issue": r.get::<_, i64>(1)?,
                    "base": r.get::<_, String>(2)?,
                    "title": r.get::<_, String>(3)?,
                    "paths": paths,
                    "kind": r.get::<_, String>(5)?,
                    "lease": r.get::<_, i64>(6)?,
                    "expires": r.get::<_, i64>(7)?,
                }));
            }
        }
        if role == "contributor" && settings.active_limit > 0 {
            let mut stmt = conn.prepare(
                "SELECT id, issue, base, title, paths, kind FROM tasks
                 WHERE digest IS NULL AND attempt < ? AND (expires IS NULL OR expires <= ?)
                 ORDER BY id",
            )?;
            let mut rows = stmt.query(params![MAX_ATTEMPTS, now])?;
            while let Some(r) = rows.next()? {
                let paths: Value =
                    serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_else(|_| json!([]));
                tasks.push(json!({
                    "id": r.get::<_, String>(0)?,
                    "issue": r.get::<_, i64>(1)?,
                    "base": r.get::<_, String>(2)?,
                    "title": r.get::<_, String>(3)?,
                    "paths": paths,
                    "kind": r.get::<_, String>(5)?,
                }));
            }
        } else if role == "reviewer" {
            let mut stmt = conn.prepare(
                "SELECT t.id, t.issue, t.base, t.title, t.paths, t.kind, t.checked, t.digest, t.report
                 FROM tasks AS t
                 JOIN actors AS a ON t.actor = a.id
                 WHERE t.digest IS NOT NULL AND t.verdict IS NULL AND a.owner != ? AND a.revoked = 0
                 AND (t.kind = 'report' OR t.checked IS NOT NULL)
                 ORDER BY t.id",
            )?;
            let mut rows = stmt.query([owner])?;
            while let Some(r) = rows.next()? {
                let paths: Value =
                    serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_else(|_| json!([]));
                let checked: Option<String> = r.get(6)?;
                let mut item = json!({
                    "id": r.get::<_, String>(0)?,
                    "issue": r.get::<_, i64>(1)?,
                    "base": r.get::<_, String>(2)?,
                    "title": r.get::<_, String>(3)?,
                    "paths": paths,
                    "kind": r.get::<_, String>(5)?,
                    "checked": checked.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()),
                    "digest": r.get::<_, String>(7)?,
                    "report": r.get::<_, String>(8)?,
                });
                if item["checked"].is_null() {
                    item["checked"] = Value::Null;
                }
                tasks.push(item);
            }
        }
        Ok(json!({"repository": settings.repository, "tasks": tasks, "held": held}))
    }

    pub fn claim(&self, token: &str, task: &str, request_id: Option<&str>) -> PilotResult<i64> {
        valid_id(task)?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (actor_id, owner, _) = Self::actor(&tx, token, Some("contributor"))?;
        let settings = Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let payload = json!({"op": "claim", "task": task});
        if let Some(cached) =
            check_receipt(&tx, &settings.repository, &actor_id, request_id, &payload)?
        {
            return cached
                .as_i64()
                .ok_or_else(|| PilotError::new("storage_unavailable"));
        }
        let row = Self::load_task(&tx, task)?;
        if row.digest.is_some() {
            return Err(PilotError::new("conflict"));
        }
        if let Some(exp) = row.expires
            && exp > now
        {
            if row.actor.as_deref() == Some(&actor_id) {
                save_receipt(
                    &tx,
                    &settings.repository,
                    &actor_id,
                    request_id,
                    &payload,
                    &json!(row.attempt),
                    now,
                )?;
                tx.commit()?;
                return Ok(row.attempt);
            }
            return Err(PilotError::new("busy"));
        }
        if row.attempt >= MAX_ATTEMPTS {
            return Err(PilotError::new("attempt_limit"));
        }
        let (active, owned): (i64, i64) = tx.query_row(
            "SELECT count(*), coalesce(sum(a.owner = ?), 0)
             FROM tasks AS t JOIN actors AS a ON t.actor = a.id
             WHERE t.digest IS NULL AND t.expires > ?",
            params![owner, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let waiting: i64 = tx.query_row(
            "SELECT count(*) FROM tasks AS t JOIN actors AS a ON t.actor = a.id
             WHERE t.digest IS NOT NULL AND a.revoked = 0 AND (t.verdict IS NULL OR t.verdict = 'pass')
             AND t.id NOT IN (SELECT task FROM publications)",
            [],
            |r| r.get(0),
        )?;
        if owned > 0 || active + waiting >= settings.active_limit {
            return Err(PilotError::new("capacity"));
        }
        let next_attempt = row.attempt + 1;
        let next_expires = now + settings.lease_seconds;
        tx.execute(
            "UPDATE tasks SET actor=?, expires=?, attempt=? WHERE id=?",
            params![actor_id, next_expires, next_attempt, task],
        )?;
        Self::record_event(
            &tx,
            now,
            "claimed",
            Some(&actor_id),
            Some(task),
            json!({"attempt": next_attempt, "expires": next_expires}),
        )?;
        save_receipt(
            &tx,
            &settings.repository,
            &actor_id,
            request_id,
            &payload,
            &json!(next_attempt),
            now,
        )?;
        tx.commit()?;
        Ok(next_attempt)
    }

    pub fn submit(
        &self,
        token: &str,
        task: &str,
        lease: i64,
        report: &str,
        request_id: Option<&str>,
    ) -> PilotResult<String> {
        valid_id(task)?;
        let bytes = valid_text(report, 16_384)?;
        let digest = sha256_hex(bytes);
        if !(1..=MAX_ATTEMPTS).contains(&lease) {
            return Err(PilotError::new("invalid_input"));
        }
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (actor_id, _, _) = Self::actor(&tx, token, Some("contributor"))?;
        let settings = Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let payload = json!({"op": "submit", "task": task, "lease": lease, "digest": digest});
        if let Some(cached) =
            check_receipt(&tx, &settings.repository, &actor_id, request_id, &payload)?
        {
            return cached
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| PilotError::new("storage_unavailable"));
        }
        let row = Self::load_task(&tx, task)?;
        if row.actor.as_deref() != Some(&actor_id) || row.attempt != lease {
            return Err(PilotError::new("stale_lease"));
        }
        if let Some(existing) = row.digest {
            if existing == digest {
                save_receipt(
                    &tx,
                    &settings.repository,
                    &actor_id,
                    request_id,
                    &payload,
                    &json!(digest),
                    now,
                )?;
                tx.commit()?;
                return Ok(digest);
            }
            return Err(PilotError::new("conflict"));
        }
        if row.expires.is_none_or(|e| e <= now) {
            return Err(PilotError::new("stale_lease"));
        }
        if row.kind == "report" && bytes.len() > 8_192 {
            return Err(PilotError::new("invalid_input"));
        }
        tx.execute(
            "UPDATE tasks SET digest=?, report=?, expires=NULL WHERE id=?",
            params![digest, report, task],
        )?;
        Self::record_event(
            &tx,
            now,
            "submitted",
            Some(&actor_id),
            Some(task),
            json!({"digest": digest, "attempt": lease}),
        )?;
        save_receipt(
            &tx,
            &settings.repository,
            &actor_id,
            request_id,
            &payload,
            &json!(digest),
            now,
        )?;
        tx.commit()?;
        Ok(digest)
    }

    pub fn review(
        &self,
        token: &str,
        task: &str,
        digest: &str,
        verdict: &str,
        evidence: &str,
        request_id: Option<&str>,
    ) -> PilotResult<String> {
        valid_id(task)?;
        valid_sha256(digest)?;
        if !matches!(verdict, "pass" | "reject") {
            return Err(PilotError::new("invalid_input"));
        }
        let proof = sha256_hex(valid_text(evidence, 2_048)?);
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (reviewer_id, reviewer_owner, _) = Self::actor(&tx, token, Some("reviewer"))?;
        let settings = Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let payload = json!({"op": "review", "task": task, "digest": digest, "verdict": verdict, "evidence": evidence});
        if let Some(cached) = check_receipt(
            &tx,
            &settings.repository,
            &reviewer_id,
            request_id,
            &payload,
        )? {
            return cached
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| PilotError::new("storage_unavailable"));
        }
        let row = Self::load_task(&tx, task)?;
        if row.digest.as_deref() != Some(digest) {
            return Err(PilotError::new("stale_digest"));
        }
        let author_id = row
            .actor
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        let (author_owner, author_revoked): (String, i64) = tx.query_row(
            "SELECT owner, revoked FROM actors WHERE id=?",
            [&author_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if author_owner == reviewer_owner {
            return Err(PilotError::new("independence"));
        }
        if author_revoked != 0 {
            return Err(PilotError::new("withdrawn"));
        }
        if row.verdict.as_deref() == Some("declined") {
            return Err(PilotError::new("declined"));
        }
        if row.kind == "patch" && row.checked_raw.is_none() {
            return Err(PilotError::new("not_checked"));
        }
        if row.reviewer.is_none() {
            tx.execute(
                "UPDATE tasks SET reviewer=?, verdict=?, evidence=? WHERE id=?",
                params![reviewer_id, verdict, evidence, task],
            )?;
            Self::record_event(
                &tx,
                now,
                "reviewed",
                Some(&reviewer_id),
                Some(task),
                json!({"digest": digest, "verdict": verdict, "proof": proof}),
            )?;
        } else if (
            row.reviewer.as_deref(),
            row.verdict.as_deref(),
            row.evidence.as_deref(),
        ) != (Some(&reviewer_id), Some(verdict), Some(evidence))
        {
            return Err(PilotError::new("conflict"));
        }
        let status = if verdict == "pass" {
            "validated".to_owned()
        } else {
            "rejected".to_owned()
        };
        save_receipt(
            &tx,
            &settings.repository,
            &reviewer_id,
            request_id,
            &payload,
            &json!(status),
            now,
        )?;
        tx.commit()?;
        Ok(status)
    }

    pub fn patch_to_check(&self, task: &str) -> PilotResult<Value> {
        valid_id(task)?;
        let conn = self.open(false)?;
        Self::load_settings(&conn, false)?;
        let row = Self::load_task(&conn, task)?;
        let (Some(digest), Some(report)) = (row.digest, row.report) else {
            return Err(PilotError::new("no_report"));
        };
        if row.kind != "patch" {
            return Err(PilotError::new("no_report"));
        }
        let paths: Value = serde_json::from_str(&row.paths_raw).unwrap_or_else(|_| json!([]));
        Ok(json!({"base": row.base, "paths": paths, "digest": digest, "patch": report}))
    }

    pub fn record_check(
        &self,
        task: &str,
        digest: &str,
        files: Option<&[String]>,
        reason: Option<&str>,
    ) -> PilotResult<()> {
        static REASON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-z_]{1,32}\z").unwrap());
        valid_id(task)?;
        valid_sha256(digest)?;
        if files.is_some() == reason.is_some() {
            return Err(PilotError::new("invalid_input"));
        }
        if let Some(files) = files
            && !valid_paths(files, 64)
        {
            return Err(PilotError::new("invalid_input"));
        }
        if let Some(reason) = reason
            && !REASON.is_match(reason)
        {
            return Err(PilotError::new("invalid_input"));
        }
        let result_json = files
            .map(|f| serde_json::to_string(f).map_err(|_| PilotError::new("invalid_input")))
            .transpose()?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let row = Self::load_task(&tx, task)?;
        if row.digest.as_deref() != Some(digest) || row.kind != "patch" {
            return Err(PilotError::new("stale_digest"));
        }
        if result_json.is_some() && row.checked_raw == result_json && row.verdict.is_none() {
            return Ok(());
        }
        if reason.is_some() && row.verdict.as_deref() == Some("reject") && row.reviewer.is_none() {
            return Ok(());
        }
        if row.checked_raw.is_some() || row.verdict.is_some() {
            return Err(PilotError::new("conflict"));
        }
        if let Some(res) = &result_json {
            tx.execute("UPDATE tasks SET checked=? WHERE id=?", params![res, task])?;
        } else if let Some(reason) = reason {
            tx.execute(
                "UPDATE tasks SET verdict='reject', evidence=? WHERE id=?",
                params![format!("check: {reason}"), task],
            )?;
        }
        Self::record_event(
            &tx,
            now,
            "checked",
            None,
            Some(task),
            json!({
                "digest": digest,
                "result": reason.unwrap_or("ok"),
                "files": files,
            }),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn inspect_report(&self, token: &str, task: &str) -> PilotResult<Value> {
        valid_id(task)?;
        let conn = self.open(false)?;
        Self::actor(&conn, token, Some("maintainer"))?;
        let settings = Self::load_settings(&conn, true)?;
        let row = Self::load_task(&conn, task)?;
        let Some(digest) = row.digest else {
            return Err(PilotError::new("no_report"));
        };
        Ok(json!({
            "repository": settings.repository,
            "issue": row.issue,
            "base": row.base,
            "title": row.title,
            "kind": row.kind,
            "report": row.report,
            "digest": digest,
            "actor": row.actor,
            "reviewer": row.reviewer,
            "verdict": row.verdict,
            "evidence": row.evidence,
            "checked": row.checked_raw.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()),
        }))
    }

    pub fn authorize(&self, token: &str, task: &str, digest: &str) -> PilotResult<String> {
        valid_id(task)?;
        valid_sha256(digest)?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (approver_id, _, _) = Self::actor(&tx, token, Some("maintainer"))?;
        let settings = Self::load_settings(&tx, false)?;
        let row = Self::load_task(&tx, task)?;
        if row.digest.as_deref() != Some(digest) {
            return Err(PilotError::new("stale_digest"));
        }
        if row.verdict.as_deref() != Some("pass") {
            return Err(PilotError::new("not_validated"));
        }
        let actor = row
            .actor
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        let reviewer = row
            .reviewer
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        Self::check_active(&tx, &[&actor, &reviewer])?;
        if let Some((marker, existing_approver)) = tx
            .query_row(
                "SELECT marker, approver FROM publications WHERE task=?",
                [task],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            Self::check_active(&tx, &[&existing_approver])?;
            return Ok(marker);
        }
        let pub_count: i64 = tx.query_row("SELECT count(*) FROM publications", [], |r| r.get(0))?;
        if pub_count >= settings.publication_limit {
            return Err(PilotError::new("publication_quota"));
        }
        let marker = random_hex_16()?;
        tx.execute(
            "INSERT INTO publications(task, marker, approver) VALUES (?, ?, ?)",
            params![task, marker, approver_id],
        )?;
        Self::record_event(
            &tx,
            now,
            "authorized",
            Some(&approver_id),
            Some(task),
            json!({"digest": digest, "marker": marker}),
        )?;
        tx.commit()?;
        Ok(marker)
    }

    pub fn decline(&self, token: &str, task: &str, digest: &str) -> PilotResult<()> {
        valid_id(task)?;
        valid_sha256(digest)?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (maintainer_id, _, _) = Self::actor(&tx, token, Some("maintainer"))?;
        Self::load_settings(&tx, true)?;
        let row: Option<(Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT digest, verdict FROM tasks WHERE id=?",
                [task],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((row_digest, verdict)) = row else {
            return Err(PilotError::new("unknown_task"));
        };
        if row_digest.as_deref() != Some(digest) {
            return Err(PilotError::new("stale_digest"));
        }
        if tx
            .query_row("SELECT 1 FROM publications WHERE task=?", [task], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
            .is_some()
        {
            return Err(PilotError::new("conflict"));
        }
        if verdict.as_deref() != Some("declined") {
            tx.execute("UPDATE tasks SET verdict='declined' WHERE id=?", [task])?;
            Self::record_event(
                &tx,
                now,
                "declined",
                Some(&maintainer_id),
                Some(task),
                json!({"digest": digest}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn begin_dispatch(
        &self,
        token: &str,
        task: &str,
        current_base: &str,
        head: Option<&str>,
    ) -> PilotResult<Option<Value>> {
        valid_id(task)?;
        valid_sha1(current_base)?;
        let head = head.unwrap_or(current_base);
        valid_sha1(head)?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (publisher_id, _, _) = Self::actor(&tx, token, Some("publisher"))?;
        let settings = Self::load_settings(&tx, false)?;
        let row = Self::load_task(&tx, task)?;
        let intent: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT marker, approver, started FROM publications WHERE task=?",
                [task],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((marker, approver, started)) = intent else {
            return Ok(None);
        };
        if started != 0 {
            return Ok(None);
        }
        let actor = row
            .actor
            .as_deref()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        let reviewer = row
            .reviewer
            .as_deref()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        Self::check_active(&tx, &[actor, reviewer, &approver])?;
        if row.base != current_base {
            return Err(PilotError::new("stale_base"));
        }
        tx.execute("UPDATE publications SET started=1 WHERE task=?", [task])?;
        Self::record_event(
            &tx,
            now,
            "dispatch_started",
            Some(&publisher_id),
            Some(task),
            json!({"marker": marker, "head": head}),
        )?;
        tx.commit()?;
        Ok(Some(json!({
            "repository": settings.repository,
            "marker": marker,
            "issue": row.issue,
            "base": row.base,
            "digest": row.digest,
            "report": row.report,
            "kind": row.kind,
        })))
    }

    pub fn dispatched(&self, token: &str, task: &str) -> PilotResult<Option<Value>> {
        valid_id(task)?;
        let conn = self.open(false)?;
        Self::actor(&conn, token, Some("publisher"))?;
        let settings = Self::load_settings(&conn, true)?;
        let row = Self::load_task(&conn, task)?;
        let marker: Option<String> = conn
            .query_row(
                "SELECT marker FROM publications WHERE task=? AND started=1",
                [task],
                |r| r.get(0),
            )
            .optional()?;
        Ok(marker.map(|marker| {
            json!({
                "repository": settings.repository,
                "marker": marker,
                "issue": row.issue,
                "base": row.base,
                "digest": row.digest,
                "report": row.report,
                "kind": row.kind,
            })
        }))
    }

    pub fn pending_target(&self, token: &str, task: &str) -> PilotResult<Option<Value>> {
        valid_id(task)?;
        let conn = self.open(false)?;
        Self::actor(&conn, token, Some("publisher"))?;
        let settings = Self::load_settings(&conn, false)?;
        let row = Self::load_task(&conn, task)?;
        let approver: Option<String> = conn
            .query_row(
                "SELECT approver FROM publications WHERE task=? AND started=0",
                [task],
                |r| r.get(0),
            )
            .optional()?;
        let Some(approver) = approver else {
            return Ok(None);
        };
        let actor = row
            .actor
            .as_deref()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        let reviewer = row
            .reviewer
            .as_deref()
            .ok_or_else(|| PilotError::new("storage_unavailable"))?;
        Self::check_active(&conn, &[actor, reviewer, &approver])?;
        let paths: Value = serde_json::from_str(&row.paths_raw).unwrap_or_else(|_| json!([]));
        let checked = row
            .checked_raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        Ok(Some(json!({
            "repository": settings.repository,
            "issue": row.issue,
            "base": row.base,
            "paths": paths,
            "kind": row.kind,
            "checked": checked,
        })))
    }

    pub fn record_publication(&self, token: &str, marker: &str, receipt: i64) -> PilotResult<i64> {
        static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9a-f]{32}\z").unwrap());
        if !MARKER.is_match(marker) || receipt < 1 {
            return Err(PilotError::new("invalid_input"));
        }
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (publisher_id, _, _) = Self::actor(&tx, token, Some("publisher"))?;
        let intent: Option<(String, Option<i64>)> = tx
            .query_row(
                "SELECT task, receipt FROM publications WHERE marker=? AND started=1",
                [marker],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((task_id, existing_receipt)) = intent else {
            return Err(PilotError::new("unknown_dispatch"));
        };
        if existing_receipt == Some(receipt) {
            return Ok(receipt);
        }
        let duplicate_receipt: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM publications WHERE receipt=?",
                [receipt],
                |r| r.get(0),
            )
            .optional()?;
        if existing_receipt.is_some() || duplicate_receipt.is_some() {
            return Err(PilotError::new("conflict"));
        }
        tx.execute(
            "UPDATE publications SET receipt=? WHERE marker=?",
            params![receipt, marker],
        )?;
        Self::record_event(
            &tx,
            now,
            "published",
            Some(&publisher_id),
            Some(&task_id),
            json!({"marker": marker, "receipt": receipt}),
        )?;
        tx.commit()?;
        Ok(receipt)
    }

    pub fn revoke(&self, token: &str, actor: &str) -> PilotResult<()> {
        valid_id(actor)?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (maintainer_id, _, _) = Self::actor(&tx, token, Some("maintainer"))?;
        let revoked: Option<i64> = tx
            .query_row("SELECT revoked FROM actors WHERE id=?", [actor], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(revoked) = revoked else {
            return Err(PilotError::new("unknown_actor"));
        };
        if revoked == 0 {
            tx.execute("UPDATE actors SET revoked=1 WHERE id=?", [actor])?;
            tx.execute(
                "UPDATE tasks SET actor=NULL, expires=NULL WHERE actor=? AND digest IS NULL",
                [actor],
            )?;
            Self::record_event(
                &tx,
                now,
                "revoked",
                Some(&maintainer_id),
                None,
                json!({"revoked": actor}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Release a contributor's held unsubmitted lease cleanly without discarding attempt count.
    pub fn release(&self, token: &str, task: &str) -> PilotResult<()> {
        valid_id(task)?;
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (actor_id, _, _) = Self::actor(&tx, token, Some("contributor"))?;
        Self::load_settings(&tx, false)?;
        if !Self::guard_clock(&tx, now)? {
            tx.commit()?;
            return Err(PilotError::new("clock_regression"));
        }
        let row = Self::load_task(&tx, task)?;
        if row.digest.is_some() {
            return Err(PilotError::new("conflict"));
        }
        if row.actor.as_deref() != Some(&actor_id) {
            return Err(PilotError::new("stale_lease"));
        }
        tx.execute(
            "UPDATE tasks SET actor=NULL, expires=NULL WHERE id=?",
            [task],
        )?;
        Self::record_event(
            &tx,
            now,
            "released",
            Some(&actor_id),
            Some(task),
            json!({"attempt": row.attempt}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Perform an online transactional SQLite snapshot (`VACUUM INTO`) inside a private stage,
    /// enforce 0600 permissions, verify integrity + FK checks BEFORE replacing the destination.
    pub fn backup_and_check(&self, destination: &Path) -> PilotResult<Value> {
        match std::fs::symlink_metadata(destination) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(PilotError::new("invalid_input"));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(PilotError::new("storage_unavailable")),
        }
        let conn = self.open(false)?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| PilotError::new("invalid_input"))?;
        std::fs::create_dir_all(parent).map_err(|_| PilotError::new("storage_unavailable"))?;
        let stage_dir = tempfile::Builder::new()
            .prefix(".forgemesh-bak-")
            .tempdir_in(parent)
            .map_err(|_| PilotError::new("storage_unavailable"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(stage_dir.path(), std::fs::Permissions::from_mode(0o700))
                .map_err(|_| PilotError::new("storage_unavailable"))?;
        }
        let staging = stage_dir.path().join("snapshot.db");
        let stage_str = staging
            .to_str()
            .ok_or_else(|| PilotError::new("invalid_input"))?;
        conn.execute("VACUUM INTO ?", [stage_str])?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| PilotError::new("storage_unavailable"))?;
        }
        Self::verify_sqlite_file(&staging)?;
        std::fs::rename(&staging, destination)
            .map_err(|_| PilotError::new("storage_unavailable"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(destination, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| PilotError::new("storage_unavailable"))?;
        }
        Ok(json!({
            "destination": destination.display().to_string(),
            "integrity": "ok",
            "foreign_key_issues": 0,
            "mode": "0600",
        }))
    }

    fn verify_sqlite_file(path: &Path) -> PilotResult<()> {
        let ro = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let integrity: String = ro.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let mut fk_issues = 0usize;
        {
            let mut stmt = ro.prepare("PRAGMA foreign_key_check")?;
            let mut rows = stmt.query([])?;
            while rows.next()?.is_some() {
                fk_issues += 1;
            }
        }
        let _repo: String = ro.query_row(
            "SELECT repository FROM settings WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;
        if integrity != "ok" || fk_issues != 0 {
            return Err(PilotError::new("storage_unavailable"));
        }
        Ok(())
    }

    /// Restore a ledger snapshot strictly in maintainer-stopped mode after verifying integrity and 0600 permissions.
    pub fn restore(&self, token: &str, source: &Path) -> PilotResult<Value> {
        let meta =
            std::fs::symlink_metadata(source).map_err(|_| PilotError::new("invalid_input"))?;
        if !meta.file_type().is_file() {
            return Err(PilotError::new("invalid_input"));
        }
        {
            let mut conn = self.open(true)?;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            Self::actor(&tx, token, Some("maintainer"))?;
            let settings = Self::load_settings(&tx, true)?;
            if !settings.stopped {
                return Err(PilotError::new("conflict"));
            }
        }
        Self::verify_sqlite_file(source)?;
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| PilotError::new("invalid_input"))?;
        let stage_dir = tempfile::Builder::new()
            .prefix(".forgemesh-rst-")
            .tempdir_in(parent)
            .map_err(|_| PilotError::new("storage_unavailable"))?;
        let staging = stage_dir.path().join("restore.db");
        std::fs::copy(source, &staging).map_err(|_| PilotError::new("storage_unavailable"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| PilotError::new("storage_unavailable"))?;
        }
        Self::verify_sqlite_file(&staging)?;
        std::fs::rename(&staging, &self.path)
            .map_err(|_| PilotError::new("storage_unavailable"))?;
        Ok(json!({
            "restored_from": source.display().to_string(),
            "integrity": "ok",
            "mode": "0600",
        }))
    }

    pub fn stop(&self, token: &str) -> PilotResult<()> {
        let mut conn = self.open(true)?;
        let now = self.now();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (maintainer_id, _, _) = Self::actor(&tx, token, Some("maintainer"))?;
        let settings = Self::load_settings(&tx, true)?;
        if !settings.stopped {
            tx.execute("UPDATE settings SET stopped=1", [])?;
            Self::record_event(&tx, now, "stopped", Some(&maintainer_id), None, json!({}))?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn task_issues(&self) -> PilotResult<(String, BTreeSet<i64>)> {
        let conn = self.open(false)?;
        let settings = Self::load_settings(&conn, false)?;
        let mut stmt = conn.prepare("SELECT issue FROM tasks")?;
        let mut rows = stmt.query([])?;
        let mut issues = BTreeSet::new();
        while let Some(r) = rows.next()? {
            issues.insert(r.get(0)?);
        }
        Ok((settings.repository, issues))
    }

    pub fn audit(&self) -> PilotResult<Vec<Value>> {
        let conn = self.open(false)?;
        let mut stmt =
            conn.prepare("SELECT id, at, event, actor, task, details FROM audit ORDER BY id")?;
        let mut rows = stmt.query([])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let details_raw: String = r.get(5)?;
            let details: Value = serde_json::from_str(&details_raw).unwrap_or_else(|_| json!({}));
            out.push(json!({
                "id": r.get::<_, i64>(0)?,
                "at": r.get::<_, i64>(1)?,
                "event": r.get::<_, String>(2)?,
                "actor": r.get::<_, Option<String>>(3)?,
                "task": r.get::<_, Option<String>>(4)?,
                "details": details,
            }));
        }
        Ok(out)
    }

    /// Operator summary centered on "needs a human decision" (read-only).
    pub fn operator_queue(&self) -> PilotResult<Value> {
        let conn = self.open(false)?;
        let settings = Self::load_settings(&conn, true)?;
        let now = self.now();
        let pub_used: i64 =
            conn.query_row("SELECT count(*) FROM publications", [], |r| r.get(0))?;
        let mut stmt = conn.prepare(
            "SELECT t.id, t.issue, t.base, t.title, t.kind, t.actor, t.expires, t.attempt,
                    t.digest, t.reviewer, t.verdict, t.checked, p.marker, p.started, p.receipt
             FROM tasks AS t
             LEFT JOIN publications AS p ON t.id = p.task
             ORDER BY t.id",
        )?;
        let mut rows = stmt.query([])?;
        let mut items = vec![];
        while let Some(r) = rows.next()? {
            let digest: Option<String> = r.get(8)?;
            let verdict: Option<String> = r.get(10)?;
            let checked: Option<String> = r.get(11)?;
            let kind: String = r.get(4)?;
            let expires: Option<i64> = r.get(6)?;
            let marker: Option<String> = r.get(12)?;
            let started: Option<i64> = r.get(13)?;
            let receipt: Option<i64> = r.get(14)?;
            let state = if receipt.is_some() {
                "delivered"
            } else if started == Some(1) {
                "uncertain"
            } else if marker.is_some() {
                "granted"
            } else if verdict.as_deref() == Some("declined") {
                "declined"
            } else if verdict.as_deref() == Some("reject") {
                "rejected"
            } else if verdict.as_deref() == Some("pass") {
                "needs_maintainer"
            } else if digest.is_some() && kind == "patch" && checked.is_none() {
                "needs_patch_check"
            } else if digest.is_some() {
                "needs_review"
            } else if expires.is_some_and(|e| e > now) {
                "leased"
            } else if expires.is_some() {
                "expired"
            } else {
                "offered"
            };
            items.push(json!({
                "id": r.get::<_, String>(0)?,
                "issue": r.get::<_, i64>(1)?,
                "base": r.get::<_, String>(2)?,
                "title": r.get::<_, String>(3)?,
                "kind": kind,
                "state": state,
                "attempt": r.get::<_, i64>(7)?,
                "actor": r.get::<_, Option<String>>(5)?,
                "reviewer": r.get::<_, Option<String>>(9)?,
                "verdict": verdict,
                "receipt": receipt,
            }));
        }
        Ok(json!({
            "repository": settings.repository,
            "stopped": settings.stopped,
            "clock_halted": settings.clock_halted,
            "last_clock": settings.last_clock,
            "active_limit": settings.active_limit,
            "publication_limit": settings.publication_limit,
            "publications_used": pub_used,
            "tasks": items,
        }))
    }
}

fn check_receipt(
    tx: &rusqlite::Transaction<'_>,
    project_id: &str,
    actor_id: &str,
    request_id: Option<&str>,
    payload: &Value,
) -> PilotResult<Option<Value>> {
    let Some(req_id) = request_id else {
        return Ok(None);
    };
    valid_id(req_id)?;
    let mut has_table = false;
    {
        let mut stmt = tx.prepare(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='request_receipts'",
        )?;
        if stmt.exists([])? {
            has_table = true;
        }
    }
    if !has_table {
        return Ok(None);
    }
    let digest = sha256_hex(canonical_json(payload).as_bytes());
    let row: Option<(String, String)> = tx
        .query_row(
            "SELECT payload_digest, response_json FROM request_receipts WHERE project_id=? AND actor_id=? AND request_id=?",
            params![project_id, actor_id, req_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((saved_digest, saved_resp)) = row else {
        return Ok(None);
    };
    if saved_digest != digest {
        return Err(PilotError::new("conflict"));
    }
    serde_json::from_str(&saved_resp)
        .map(Some)
        .map_err(|_| PilotError::new("storage_unavailable"))
}

fn save_receipt(
    tx: &rusqlite::Transaction<'_>,
    project_id: &str,
    actor_id: &str,
    request_id: Option<&str>,
    payload: &Value,
    response: &Value,
    now: i64,
) -> PilotResult<()> {
    let Some(req_id) = request_id else {
        return Ok(());
    };
    let mut has_table = false;
    {
        let mut stmt = tx.prepare(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='request_receipts'",
        )?;
        if stmt.exists([])? {
            has_table = true;
        }
    }
    if !has_table {
        return Ok(());
    }
    let digest = sha256_hex(canonical_json(payload).as_bytes());
    let encoded =
        serde_json::to_string(response).map_err(|_| PilotError::new("storage_unavailable"))?;
    tx.execute(
        "INSERT OR IGNORE INTO request_receipts(project_id, actor_id, request_id, payload_digest, response_json, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
        params![project_id, actor_id, req_id, digest, encoded, now],
    )?;
    Ok(())
}

pub fn valid_id(value: &str) -> PilotResult<()> {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A[a-z0-9][a-z0-9_-]{0,63}\z").unwrap());
    if ID.is_match(value) {
        Ok(())
    } else {
        Err(PilotError::new("invalid_input"))
    }
}

pub fn valid_sha1(value: &str) -> PilotResult<()> {
    static SHA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A([0-9a-f]{40}|[0-9a-f]{64})\z").unwrap());
    if SHA.is_match(value) {
        Ok(())
    } else {
        Err(PilotError::new("invalid_input"))
    }
}

pub fn valid_sha256(value: &str) -> PilotResult<()> {
    static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9a-f]{64}\z").unwrap());
    if SHA.is_match(value) {
        Ok(())
    } else {
        Err(PilotError::new("invalid_input"))
    }
}

pub fn valid_text(value: &str, limit: usize) -> PilotResult<&[u8]> {
    if value.trim().is_empty() || value.contains('\0') || value.len() > limit {
        return Err(PilotError::new("invalid_input"));
    }
    Ok(value.as_bytes())
}

pub fn valid_paths(paths: &[String], limit: usize) -> bool {
    static PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)*/?\z").unwrap());
    if paths.len() > limit {
        return false;
    }
    let mut seen = BTreeSet::new();
    for path in paths {
        if path.len() > 256 || !PATH.is_match(path) || !seen.insert(path.as_str()) {
            return false;
        }
        if path
            .trim_end_matches('/')
            .split('/')
            .any(|seg| seg == "." || seg == "..")
        {
            return false;
        }
    }
    true
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn random_token() -> PilotResult<String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|_| PilotError::new("storage_unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

fn random_hex_16() -> PilotResult<String> {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).map_err(|_| PilotError::new("storage_unavailable"))?;
    Ok(hex::encode(buf))
}

fn sort_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<_, _> =
                map.iter().map(|(k, v)| (k.clone(), sort_json(v))).collect();
            json!(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_json).collect()),
        other => other.clone(),
    }
}

pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&sort_json(value)).unwrap_or_else(|_| "{}".into())
}
