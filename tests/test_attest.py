import os
import subprocess
from pathlib import Path

import pytest

from forgemesh import attest, sandbox

DIGEST = "ghcr.io/forgemesh-io/nexus@sha256:" + "a" * 64


def _git(repo: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True, text=True, check=True,
    ).stdout.strip()


def _init_repo(repo: Path) -> str:
    repo.mkdir(parents=True, exist_ok=True)
    _git(repo, "init", "-q")
    (repo / "tracked").write_text("committed\n")
    _git(repo, "add", "tracked")
    _git(
        repo,
        "-c", "user.name=Test",
        "-c", "user.email=test@example.org",
        "-c", "commit.gpgSign=false",
        "commit", "-qm", "Fixture",
    )
    return _git(repo, "rev-parse", "HEAD")


def _install_fake_docker(bin_dir: Path) -> None:
    docker = bin_dir / "docker"
    docker.write_text(
        "#!/bin/sh\n"
        "set -eu\n"
        "for arg; do\n"
        "  case \"$arg\" in type=bind,src=*,dst=/work) ws=${arg#type=bind,src=}; ws=${ws%,dst=/work};; esac\n"
        "done\n"
        "test \"$(cat \"$ws/tracked\")\" = committed\n"
        "test ! -e \"$ws/untracked.txt\"\n"
        "test ! -e \"$ws/.git\"\n"
        "echo 'sensitive build log'\n"
    )
    docker.chmod(0o755)


def _task(**extra):
    return {
        "id": "TS-0001",
        "swarm": "nexus",
        "title": "Check committed tree",
        "objective": "Verify only committed HEAD is tested",
        "type": "research",
        "priority": 1,
        "risk": "low",
        "acceptance": ["Provide evidence"],
        "validation": {"commands": ["check-committed"]},
        **extra,
    }


def test_attest_uses_committed_head_not_dirty_working_tree(tmp_path, monkeypatch):
    repo = tmp_path / "repo"
    sha = _init_repo(repo)
    (repo / "tracked").write_text("dirty\n")
    (repo / "untracked.txt").write_text("local edit\n")

    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    _install_fake_docker(bin_dir)
    monkeypatch.setenv("PATH", f"{bin_dir}:{os.environ.get('PATH', '')}")

    report = attest.run(_task(), repo, DIGEST)
    assert report["subject"] == [{"name": "git-commit", "digest": {"gitCommit": sha}}]
    assert report["predicate"]["passed"] is True
    assert report["predicate"]["results"][0]["log_tail"] == ""

    opt_in = attest.run(_task(), repo, DIGEST, include_logs=True)
    assert "sensitive build log" in opt_in["predicate"]["results"][0]["log_tail"]


def test_attest_rejects_non_container_and_unapproved_gpu(tmp_path):
    repo = tmp_path / "repo"
    _init_repo(repo)

    with pytest.raises(ValueError, match="only container tasks"):
        attest.run(_task(execution="native"), repo, DIGEST)

    with pytest.raises(ValueError, match="explicit --gpu"):
        attest.run(_task(profile="gpu"), repo, DIGEST, gpu=False)


def test_attest_rejects_submodules(tmp_path):
    repo = tmp_path / "repo"
    _init_repo(repo)
    (repo / ".gitmodules").write_text('[submodule "sub"]\n')
    _git(repo, "add", ".gitmodules")
    _git(
        repo,
        "-c", "user.name=Test",
        "-c", "user.email=test@example.org",
        "-c", "commit.gpgSign=false",
        "commit", "-qm", "Add submodule manifest",
    )

    with pytest.raises(ValueError, match="submodules"):
        attest.run(_task(), repo, DIGEST)


def test_sandbox_gpu_mounts_only_render_nodes(tmp_path, monkeypatch):
    monkeypatch.setattr(sandbox, "_render_nodes", lambda: [(Path("/dev/dri/renderD128"), 44)])
    args = sandbox.docker_args(DIGEST, tmp_path, ["true"], gpu=True)
    assert "--device" in args
    assert "/dev/dri/renderD128" in args
    assert "/dev/dri" not in args
    assert "--group-add" in args and "44" in args
