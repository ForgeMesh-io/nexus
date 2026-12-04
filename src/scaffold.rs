use anyhow::{Context, Result, bail, ensure};
use regex::{Captures, Regex};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
};

const WORKFLOW: &str = include_str!("../templates/swarm/.github/workflows/forgemesh.yml");
const PULL_REQUEST: &str = include_str!("../templates/swarm/.github/pull_request_template.md");
const AGENTS: &str = include_str!("../templates/swarm/AGENTS.md");
const CODEOWNERS: &str = include_str!("../templates/swarm/CODEOWNERS");

static SWARM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9-]{1,31}\z").unwrap());
static LOGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9-]{0,38}\z").unwrap());
static COMMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[0-9a-f]{40}\z").unwrap());
static CODENAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Z][A-Z0-9-]{0,31}\z").unwrap());
static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"__(NEXUS_SHA|CODENAME|OBJECTIVE|MAINTAINER)__").unwrap());

pub struct Report {
    pub written: Vec<String>,
    pub skipped: Vec<String>,
    pub task: Option<String>,
}

/// Install the native files into *root*.
///
/// A preflight validates the existing configuration and every target path
/// before any write: an incompatible policy, an invalid existing task, or a
/// symlinked/blocked required path aborts the command. Existing files are kept,
/// so a valid rerun preserves local edits. The final configuration must pass
/// `check-config` before success is reported.
pub fn init(
    root: &Path,
    swarm: &str,
    maintainer: &str,
    nexus_ref: &str,
    objective: &str,
    codename: Option<&str>,
) -> Result<Report> {
    let maintainer = maintainer.strip_prefix('@').unwrap_or(maintainer);
    let codename = codename
        .map(str::to_owned)
        .unwrap_or_else(|| swarm.to_ascii_uppercase());
    ensure!(
        SWARM.is_match(swarm),
        "--swarm must be a lowercase name such as 'example-swarm'"
    );
    ensure!(
        LOGIN.is_match(maintainer),
        "--maintainer must be a GitHub login, not an email or a path"
    );
    ensure!(
        COMMIT.is_match(nexus_ref),
        "--nexus-ref must be the full 40-character commit SHA under review"
    );
    ensure!(
        CODENAME.is_match(&codename),
        "--codename must use uppercase letters, digits or hyphens"
    );
    ensure!(
        !objective.is_empty()
            && objective.chars().count() <= 200
            && !objective.contains('\n')
            && !objective.contains('\r'),
        "--objective must be one line of at most 200 characters"
    );

    fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    let root = fs::canonicalize(root).with_context(|| format!("resolving {}", root.display()))?;
    check_directory(&root, ".forgemesh/tasks")?;

    let existing_tasks = task_files(&root.join(".forgemesh/tasks"))?;
    let policy_exists = materialized(&root, ".forgemesh/policy.json")?;
    if policy_exists {
        let (policy, _) = crate::config::load(&root)
            .context("existing configuration is invalid; fix it before running init")?;
        ensure!(
            policy["swarm"] == swarm,
            "existing .forgemesh/policy.json belongs to swarm '{}', not '{swarm}'",
            policy["swarm"].as_str().unwrap_or("?")
        );
        ensure!(
            policy["maintainers"].as_array().is_some_and(|logins| logins
                .iter()
                .any(|login| login.as_str() == Some(maintainer))),
            "existing .forgemesh/policy.json does not list maintainer '{maintainer}'; edit it explicitly"
        );
    } else {
        for path in &existing_tasks {
            let task = crate::config::task(path)?;
            ensure!(
                task["swarm"] == swarm,
                "{}: swarm does not match '{swarm}'",
                path.display()
            );
        }
    }

    let values: [(&str, &str); 4] = [
        ("NEXUS_SHA", nexus_ref),
        ("CODENAME", codename.as_str()),
        ("OBJECTIVE", objective),
        ("MAINTAINER", maintainer),
    ];
    let render = |template: &str| {
        TOKEN
            .replace_all(template, |captures: &Captures| {
                let name = &captures[1];
                values
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| *value)
                    .unwrap_or_default()
            })
            .into_owned()
    };

    let policy = json!({
        "swarm": swarm,
        "maintainers": [maintainer],
        "max_active_claims_per_user": 1,
        "protected_paths": [".forgemesh/**", ".github/**", "CODEOWNERS", "AGENTS.md"],
    });
    let mut files = BTreeMap::new();
    files.insert(
        ".github/workflows/forgemesh.yml".to_owned(),
        render(WORKFLOW),
    );
    files.insert(
        ".github/pull_request_template.md".to_owned(),
        render(PULL_REQUEST),
    );
    files.insert("AGENTS.md".to_owned(), render(AGENTS));
    files.insert("CODEOWNERS".to_owned(), render(CODEOWNERS));
    files.insert(".forgemesh/policy.json".to_owned(), json_text(&policy)?);

    let task = if existing_tasks.is_empty() {
        let id = format!("{}-0001", task_prefix(&codename));
        let task_path = format!(".forgemesh/tasks/{id}.json");
        files.insert(
            task_path.clone(),
            json_text(&json!({
                "id": id,
                "swarm": swarm,
                "title": truncate(&format!("Document: {objective}"), 120),
                "objective": format!("Document this project objective in the README: {objective}"),
                "description": "Edit README.md to explain the objective, how to run the tests and where coordination happens. Adjust this task's acceptance and files before claiming it.",
                "type": "documentation",
                "priority": 2,
                "risk": "low",
                "files": ["README.md"],
                "acceptance": [
                    "README explains the project objective and the first contribution path",
                    "forgemesh check-config . still passes",
                ],
                "execution": "none",
            }))?,
        );
        Some(task_path)
    } else {
        None
    };

    let mut to_write = vec![];
    let mut skipped = vec![];
    for (relative, text) in files {
        if materialized(&root, &relative)? {
            skipped.push(relative);
        } else {
            to_write.push((relative, text));
        }
    }

    let mut written = vec![];
    for (relative, text) in to_write {
        let path = root.join(&relative);
        if let Some(parent) = path.parent()
            && let Err(error) = fs::create_dir_all(parent)
        {
            remove_written(&root, &written);
            return Err(error).with_context(|| format!("creating {}", parent.display()));
        }
        let result = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("creating {}", path.display()))
            .and_then(|mut file| {
                file.write_all(text.as_bytes())
                    .with_context(|| format!("writing {}", path.display()))
            });
        if let Err(error) = result {
            let _ = fs::remove_file(&path);
            remove_written(&root, &written);
            return Err(error);
        }
        written.push(relative);
    }

    if let Err(error) = crate::config::load(&root) {
        remove_written(&root, &written);
        return Err(error)
            .context("generated configuration failed check-config; removed new files");
    }

    Ok(Report {
        written,
        skipped,
        task,
    })
}

fn task_prefix(codename: &str) -> String {
    let mut prefix: String = codename
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    if prefix.len() < 2 {
        prefix.push('X');
    }
    prefix
}

fn truncate(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().take(limit).collect();
    if out.len() < text.len() {
        while out.chars().count() >= limit {
            out.pop();
        }
        out.push('…');
    }
    out
}

fn json_text(value: &Value) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

fn task_files(tasks_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = match fs::read_dir(tasks_dir) {
        Ok(items) => items
            .map(|item| item.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == ErrorKind::NotFound => vec![],
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", tasks_dir.display()));
        }
    };
    paths.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    paths.sort();
    Ok(paths)
}

pub(crate) fn check_directory(root: &Path, relative: &str) -> Result<()> {
    check_components(root, Path::new(relative))
}

fn check_components(root: &Path, relative: &Path) -> Result<()> {
    let mut directory = root.to_path_buf();
    for component in relative.components() {
        directory.push(component);
        match fs::symlink_metadata(&directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                bail!("refusing to use symlinked {}", directory.display());
            }
            Ok(metadata) if !metadata.is_dir() => {
                bail!("refusing to use non-directory {}", directory.display());
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(error).with_context(|| format!("checking {}", directory.display()));
            }
        }
    }
    Ok(())
}

fn materialized(root: &Path, relative: &str) -> Result<bool> {
    let relative = Path::new(relative);
    if let Some(parent) = relative.parent() {
        check_components(root, parent)?;
    }

    let path = root.join(relative);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            bail!("refusing to use symlinked {}", path.display());
        }
        Ok(metadata) if metadata.is_dir() => {
            bail!("refusing to use directory as {}", path.display());
        }
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("checking {}", path.display())),
    }
}

fn remove_written(root: &Path, written: &[String]) {
    for relative in written {
        let _ = fs::remove_file(root.join(relative));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_prefix_is_a_schema_safe_id() {
        assert_eq!(task_prefix("EXAMPLE-SWARM"), "EXAMPLESWARM");
        assert_eq!(task_prefix("A"), "AX");
        assert_eq!(task_prefix("ABCDEFGHIJKLMNOPQRSTUV"), "ABCDEFGHIJKLMNOP");
    }

    #[test]
    fn task_title_is_bounded() {
        let title = truncate(&format!("Document: {}", "é".repeat(200)), 120);
        assert!(title.chars().count() <= 120);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn rendered_values_are_not_rescanned() {
        let values = [
            ("NEXUS_SHA", "a".repeat(40)),
            ("CODENAME", "TEST".to_owned()),
            ("OBJECTIVE", "__MAINTAINER__".to_owned()),
            ("MAINTAINER", "alice".to_owned()),
        ];
        let output = TOKEN
            .replace_all("__OBJECTIVE__ __MAINTAINER__", |captures: &Captures| {
                values
                    .iter()
                    .find(|(key, _)| *key == &captures[1])
                    .map(|(_, value)| value.as_str())
                    .unwrap_or_default()
            })
            .into_owned();
        assert_eq!(output, "__MAINTAINER__ alice");
    }
}
