use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const REF: &str = "0123456789abcdef0123456789abcdef01234567";
const SWARM: &str = "example-swarm";
const OBJECTIVE: &str = "Improve example maintenance.";

fn run(root: &Path, swarm: &str, maintainer: &str, reference: &str, objective: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forgemesh"))
        .arg("init")
        .arg(root)
        .args(["--swarm", swarm])
        .args(["--maintainer", maintainer])
        .args(["--nexus-ref", reference])
        .args(["--objective", objective])
        .output()
        .unwrap()
}

fn ok(root: &Path, swarm: &str, maintainer: &str, reference: &str, objective: &str) -> Output {
    let result = run(root, swarm, maintainer, reference, objective);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result
}

fn check_config(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forgemesh"))
        .arg("check-config")
        .arg(root)
        .output()
        .unwrap()
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn init_scaffolds_a_usable_repository_and_a_documentation_task() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let result = ok(root, SWARM, "@alice", REF, OBJECTIVE);
    let stdout = String::from_utf8_lossy(&result.stdout);

    let policy: Value = serde_json::from_str(&text(&root.join(".forgemesh/policy.json"))).unwrap();
    assert_eq!(policy["swarm"], SWARM);
    assert_eq!(policy["maintainers"], json!(["alice"]));

    let tasks: Vec<_> = fs::read_dir(root.join(".forgemesh/tasks"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(tasks.len(), 1);
    let task_path = &tasks[0];
    assert_eq!(
        task_path.file_name().unwrap().to_str().unwrap(),
        "EXAMPLESWARM-0001.json"
    );
    let task: Value = serde_json::from_str(&text(task_path)).unwrap();
    assert_eq!(task["id"], "EXAMPLESWARM-0001");
    assert_eq!(task["swarm"], SWARM);
    assert_eq!(task["type"], "documentation");
    assert_eq!(task["execution"], "none");
    assert_eq!(task["files"], json!(["README.md"]));
    assert!(task["objective"].as_str().unwrap().contains(OBJECTIVE));
    assert!(stdout.contains(".forgemesh/tasks/EXAMPLESWARM-0001.json"));

    let workflow = text(&root.join(".github/workflows/forgemesh.yml"));
    assert_eq!(workflow.matches(REF).count(), 2);
    assert!(workflow.contains("rust-coordinator: true"));
    assert!(!workflow.contains("pull_request_target:"));
    assert!(workflow.contains("schedule:") && workflow.contains("issue_comment:"));
    assert!(!workflow.contains("__NEXUS_SHA__"));
    let coordinator =
        text(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/coordinator.yml"));
    assert!(coordinator.contains("rust-coordinator:"));
    let agents = text(&root.join("AGENTS.md"));
    assert!(agents.contains("swarm EXAMPLE-SWARM"));
    assert!(agents.contains(OBJECTIVE));
    assert!(!agents.contains("__CODENAME__") && !agents.contains("__OBJECTIVE__"));
    let owners = text(&root.join("CODEOWNERS"));
    assert!(owners.contains("@alice"));
    assert!(!owners.contains("__MAINTAINER__"));

    let checked = check_config(root);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert!(String::from_utf8_lossy(&checked.stdout).contains("1 task(s)"));

    // A valid rerun keeps the generated task instead of adding another one.
    let before = text(task_path);
    ok(root, SWARM, "@alice", REF, OBJECTIVE);
    assert_eq!(text(task_path), before);
    assert_eq!(
        fs::read_dir(root.join(".forgemesh/tasks")).unwrap().count(),
        1
    );
}

#[test]
fn init_preserves_valid_local_edits_on_rerun() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, SWARM, "alice", REF, OBJECTIVE);

    let policy_path = root.join(".forgemesh/policy.json");
    let mut policy: Value = serde_json::from_str(&text(&policy_path)).unwrap();
    policy["maintainers"] = json!(["alice", "bob"]);
    fs::write(
        &policy_path,
        serde_json::to_string_pretty(&policy).unwrap() + "\n",
    )
    .unwrap();

    let agents_path = root.join("AGENTS.md");
    let agents = text(&agents_path) + "\nLocal note kept by init.\n";
    fs::write(&agents_path, &agents).unwrap();

    let task_path = root.join(".forgemesh/tasks/EXAMPLESWARM-0001.json");
    let mut task: Value = serde_json::from_str(&text(&task_path)).unwrap();
    task["priority"] = json!(0);
    fs::write(
        &task_path,
        serde_json::to_string_pretty(&task).unwrap() + "\n",
    )
    .unwrap();

    ok(root, SWARM, "alice", REF, OBJECTIVE);

    let policy: Value = serde_json::from_str(&text(&policy_path)).unwrap();
    assert_eq!(policy["maintainers"], json!(["alice", "bob"]));
    assert_eq!(text(&agents_path), agents);
    let task: Value = serde_json::from_str(&text(&task_path)).unwrap();
    assert_eq!(task["priority"], 0);
    assert_eq!(
        fs::read_dir(root.join(".forgemesh/tasks")).unwrap().count(),
        1
    );
    assert!(check_config(root).status.success());
}

#[test]
fn init_refuses_an_incompatible_policy_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let policy = root.join(".forgemesh/policy.json");
    fs::create_dir_all(policy.parent().unwrap()).unwrap();
    fs::write(&policy, "{\"swarm\":\"keep\",\"maintainers\":[\"me\"]}").unwrap();

    let result = run(root, SWARM, "alice", REF, OBJECTIVE);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("belongs to swarm"));
    assert_eq!(
        text(&policy),
        "{\"swarm\":\"keep\",\"maintainers\":[\"me\"]}"
    );
    assert!(!root.join("AGENTS.md").exists());
    assert!(!root.join(".github").exists());
    assert!(!root.join(".forgemesh/tasks").exists());
}

#[test]
fn init_refuses_an_incompatible_existing_task_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let tasks = root.join(".forgemesh/tasks");
    fs::create_dir_all(&tasks).unwrap();
    fs::write(
        tasks.join("OTHER-0001.json"),
        serde_json::to_string(&json!({
            "id": "OTHER-0001",
            "swarm": "other-swarm",
            "title": "Existing task",
            "objective": "An existing task for another swarm",
            "type": "documentation",
            "priority": 2,
            "risk": "low",
            "acceptance": ["Existing acceptance"],
            "execution": "none",
        }))
        .unwrap(),
    )
    .unwrap();

    let result = run(root, SWARM, "alice", REF, OBJECTIVE);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("swarm does not match"));
    assert!(!root.join(".forgemesh/policy.json").exists());
    assert!(!root.join("AGENTS.md").exists());
}

#[test]
fn init_reports_failure_and_rolls_back_when_check_config_fails() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let tasks = root.join(".forgemesh/tasks");
    fs::create_dir_all(&tasks).unwrap();
    for (id, dependency) in [
        ("CYCLEA-0001", "CYCLEB-0001"),
        ("CYCLEB-0001", "CYCLEA-0001"),
    ] {
        fs::write(
            tasks.join(format!("{id}.json")),
            serde_json::to_string(&json!({
                "id": id,
                "swarm": SWARM,
                "title": "Cyclic task",
                "objective": "A task that forms a dependency cycle",
                "type": "documentation",
                "priority": 2,
                "risk": "low",
                "depends_on": [dependency],
                "acceptance": ["Existing acceptance"],
                "execution": "none",
            }))
            .unwrap(),
        )
        .unwrap();
    }

    let result = run(root, SWARM, "alice", REF, OBJECTIVE);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("dependency cycle"));
    assert!(!root.join(".forgemesh/policy.json").exists());
    assert!(!root.join("AGENTS.md").exists());
    assert!(tasks.join("CYCLEA-0001.json").exists());
    assert!(tasks.join("CYCLEB-0001.json").exists());
}

#[test]
fn init_rejects_invalid_arguments_before_writing() {
    let cases = [
        ("Example Swarm", "alice", REF.to_owned(), OBJECTIVE),
        (
            "example-swarm",
            "alice@example.org",
            REF.to_owned(),
            OBJECTIVE,
        ),
        ("example-swarm", "alice", "main".to_owned(), OBJECTIVE),
        (
            "example-swarm",
            "alice",
            format!("{REF}\nuses: evil/action@main"),
            OBJECTIVE,
        ),
        (
            "example-swarm",
            "alice",
            REF.to_owned(),
            "line one\n- injected",
        ),
    ];
    for (swarm, maintainer, reference, objective) in cases {
        let dir = tempfile::tempdir().unwrap();
        let result = run(dir.path(), swarm, maintainer, &reference, objective);
        assert!(!result.status.success(), "accepted invalid arguments");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[cfg(unix)]
#[test]
fn init_refuses_symlinked_paths_before_writing() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    let external_policy = outside.path().join("policy.json");
    fs::write(&external_policy, "sentinel policy").unwrap();
    symlink(outside.path(), root.join(".forgemesh")).unwrap();

    let result = run(root, SWARM, "alice", REF, OBJECTIVE);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("symlink"));
    assert_eq!(text(&external_policy), "sentinel policy");
    assert!(!outside.path().join("tasks").exists());
    assert!(!root.join("AGENTS.md").exists());

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    let external_agents = outside.path().join("AGENTS.md");
    fs::write(&external_agents, "sentinel agents").unwrap();
    symlink(&external_agents, root.join("AGENTS.md")).unwrap();

    let result = run(root, SWARM, "alice", REF, OBJECTIVE);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("symlink"));
    assert_eq!(text(&external_agents), "sentinel agents");
    assert!(!root.join(".forgemesh/policy.json").exists());
}

#[test]
fn first_documentation_task_can_be_edited_and_still_validates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    ok(root, SWARM, "alice", REF, OBJECTIVE);
    let path = root.join(".forgemesh/tasks/EXAMPLESWARM-0001.json");
    let mut task: Value = serde_json::from_str(&text(&path)).unwrap();
    task["title"] = json!("Document the project objective");
    task["priority"] = json!(1);
    task["acceptance"] = json!(["README explains how to run the tests"]);
    fs::write(&path, serde_json::to_string_pretty(&task).unwrap() + "\n").unwrap();

    let checked = check_config(root);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
}
