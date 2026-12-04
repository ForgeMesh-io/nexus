//! Isolated unified-diff form and path-scope verification inside Bubblewrap.
//!
//! Nothing from an untrusted patch is ever executed: `git apply --numstat` and
//! `git apply --check` inspect the diff against a `.git`-free `git archive` tree
//! at the pinned commit.

use crate::pilot::{PilotError, PilotResult, valid_paths, valid_sha1};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn has_forbidden_diff_header(patch: &str) -> bool {
    for line in patch.lines() {
        if line.starts_with("old mode")
            || line.starts_with("new mode")
            || line.starts_with("rename ")
            || line.starts_with("copy ")
            || line.starts_with("similarity index")
            || line.starts_with("dissimilarity index")
            || line.starts_with("GIT binary patch")
            || line.starts_with("Binary files ")
        {
            return true;
        }
        if let Some(mode) = line
            .strip_prefix("new file mode ")
            .or_else(|| line.strip_prefix("deleted file mode "))
            && mode != "100644"
        {
            return true;
        }
    }
    false
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|dir| dir.join(bin))
            .find(|p| p.is_file())
    })
}

fn sandboxed(command: &[&str], binds: &[(&Path, &str, bool)], chdir: &str) -> PilotResult<Output> {
    if find_in_path("bwrap").is_none() {
        return Err(PilotError::new("sandbox_unavailable"));
    }
    let mut args: Vec<String> = vec![
        "--unshare-all".into(),
        "--die-with-parent".into(),
        "--new-session".into(),
        "--clearenv".into(),
        "--setenv".into(),
        "PATH".into(),
        "/usr/bin:/bin".into(),
        "--setenv".into(),
        "HOME".into(),
        "/tmp".into(),
        "--setenv".into(),
        "GIT_CONFIG_NOSYSTEM".into(),
        "1".into(),
        "--setenv".into(),
        "GIT_CEILING_DIRECTORIES".into(),
        "/".into(),
        "--setenv".into(),
        "LC_ALL".into(),
        "C".into(),
        "--ro-bind".into(),
        "/usr".into(),
        "/usr".into(),
        "--proc".into(),
        "/proc".into(),
        "--dev".into(),
        "/dev".into(),
        "--tmpfs".into(),
        "/tmp".into(),
    ];
    for sys_path in ["/lib", "/lib64", "/bin"] {
        let p = Path::new(sys_path);
        if let Ok(meta) = fs::symlink_metadata(p) {
            if meta.file_type().is_symlink() {
                if let Ok(target) = fs::read_link(p) {
                    args.push("--symlink".into());
                    args.push(target.to_string_lossy().into_owned());
                    args.push(sys_path.into());
                }
            } else if meta.is_dir() {
                args.push("--ro-bind".into());
                args.push(sys_path.into());
                args.push(sys_path.into());
            }
        }
    }
    for (src, dst, writable) in binds {
        args.push(if *writable { "--bind" } else { "--ro-bind" }.into());
        args.push(src.to_string_lossy().into_owned());
        args.push((*dst).into());
    }
    args.push("--chdir".into());
    args.push(chdir.into());
    args.push("--".into());
    for part in command {
        args.push((*part).into());
    }
    Command::new("bwrap")
        .args(&args)
        .output()
        .map_err(|_| PilotError::new("sandbox_unavailable"))
}

fn covered(path: &str, scopes: &[String]) -> bool {
    scopes
        .iter()
        .any(|scope| path == scope || (scope.ends_with('/') && path.starts_with(scope)))
}

pub fn check_patch(
    repository: &Path,
    base: &str,
    paths: &[String],
    patch: &str,
) -> PilotResult<Value> {
    valid_sha1(base)?;
    if paths.is_empty() || !valid_paths(paths, 16) {
        return Err(PilotError::new("invalid_input"));
    }
    if has_forbidden_diff_header(patch) {
        return Ok(json!({"ok": false, "reason": "forbidden_change"}));
    }
    let repo = repository
        .canonicalize()
        .map_err(|_| PilotError::new("invalid_input"))?;
    let scratch = tempfile::Builder::new()
        .prefix("nexus-check-")
        .tempdir()
        .map_err(|_| PilotError::new("storage_unavailable"))?;
    fs::create_dir(scratch.path().join("work"))
        .map_err(|_| PilotError::new("storage_unavailable"))?;
    fs::write(scratch.path().join("patch"), patch.as_bytes())
        .map_err(|_| PilotError::new("storage_unavailable"))?;
    let binds = [
        (repo.as_path(), "/repo", false),
        (scratch.path(), "/scratch", true),
    ];
    let extract = sandboxed(
        &[
            "sh",
            "-c",
            r#"git -C /repo archive --format=tar -o /scratch/base.tar "$1" && tar -xf /scratch/base.tar -C /scratch/work && rm /scratch/base.tar"#,
            "sh",
            base,
        ],
        &binds,
        "/tmp",
    )?;
    if !extract.status.success() {
        return Err(PilotError::new("base_unavailable"));
    }
    let listed = sandboxed(
        &["git", "apply", "--numstat", "-z", "/scratch/patch"],
        &binds,
        "/scratch/work",
    )?;
    if !listed.status.success() {
        return Ok(json!({"ok": false, "reason": "does_not_apply"}));
    }
    let mut files = vec![];
    for entry in listed.stdout.split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let text = String::from_utf8_lossy(entry);
        let mut cols = text.splitn(3, '\t');
        let (_, _, Some(file)) = (cols.next(), cols.next(), cols.next()) else {
            return Ok(json!({"ok": false, "reason": "does_not_apply"}));
        };
        files.push(file.to_owned());
    }
    if files.is_empty() {
        return Ok(json!({"ok": false, "reason": "does_not_apply"}));
    }
    let unique: BTreeSet<String> = files.iter().cloned().collect();
    let deduped: Vec<String> = unique.into_iter().collect();
    if !valid_paths(&deduped, 64)
        || deduped
            .iter()
            .any(|file| file.split('/').any(|seg| seg == ".git"))
    {
        return Ok(json!({"ok": false, "reason": "forbidden_change"}));
    }
    if !deduped.iter().all(|file| covered(file, paths)) {
        return Ok(json!({"ok": false, "reason": "out_of_scope"}));
    }
    let applies = sandboxed(
        &["git", "apply", "--check", "/scratch/patch"],
        &binds,
        "/scratch/work",
    )?;
    if !applies.status.success() {
        return Ok(json!({"ok": false, "reason": "does_not_apply"}));
    }
    Ok(json!({"ok": true, "files": deduped}))
}
