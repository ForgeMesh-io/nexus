"""Test-result attestations (in-toto Statement v1 layout, unsigned).

A signature only proves who made a claim, not that the claim is true: these
reports are evidence for independent validators, never a substitute for them.
"""

from __future__ import annotations

import hashlib
import platform
import re
import subprocess
import tempfile
from datetime import datetime, timezone
from pathlib import Path

from . import capabilities, sandbox

PREDICATE = "https://forgemesh-io.github.io/registry/attestation/test-result/v1"
MAX_LOG = 20_000
SHA_RE = re.compile(r"^(?:[0-9a-f]{40}|[0-9a-f]{64})$")


def _scrub(text: str) -> str:
    home = str(Path.home())
    return text.replace(home, "~")[-MAX_LOG:]


def git_head(repo: Path) -> str:
    sha = subprocess.run(
        ["git", "-C", str(repo), "rev-parse", "--verify", "HEAD^{commit}"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    if not SHA_RE.match(sha):
        raise ValueError(f"invalid source commit: {sha!r}")
    return sha


def _export_committed(repo: Path, sha: str, dest: Path) -> None:
    """Export the exact committed tree at ``sha``, failing closed if submodules exist."""
    tree = subprocess.run(
        ["git", "-C", str(repo), "ls-tree", "-r", "-z", sha],
        capture_output=True, check=True,
    )
    for entry in tree.stdout.split(b"\0"):
        if not entry:
            continue
        if entry.startswith(b"160000 ") or entry.split(b"\t", 1)[-1] == b".gitmodules":
            raise ValueError("submodules are not supported in committed-tree attestation")
    archive = dest.parent / "source.tar"
    subprocess.run(
        ["git", "-C", str(repo), "archive", "--format=tar", "--output", str(archive), sha],
        check=True,
    )
    subprocess.run(
        ["tar", "--no-same-owner", "--no-same-permissions", "-xf", str(archive), "-C", str(dest)],
        check=True,
    )


def run(task: dict, source: Path, image: str | None, mode: str = "container", *,
        gpu: bool = False, include_logs: bool = False) -> dict:
    if mode != "container" or task.get("execution", "container") != "container":
        raise ValueError("only container tasks are automated; native runs must be performed and reported by a human")
    gpu_task = task.get("profile") in ("gpu", "gameplay")
    if gpu_task and not gpu:
        raise ValueError("GPU validation requires explicit --gpu approval")
    commands = task.get("validation", {}).get("commands", [])
    if not commands:
        raise ValueError("no validation commands declared")
    if not image:
        raise ValueError("no validation image specified")
    source = Path(source)
    sha = git_head(source)
    results = []
    with tempfile.TemporaryDirectory(prefix="forgemesh-attest-") as stage:
        checkout = Path(stage) / "checkout"
        checkout.mkdir()
        _export_committed(source, sha, checkout)
        for cmd in commands:
            r = sandbox.run(image, checkout, ["sh", "-c", cmd], gpu=bool(gpu and gpu_task))
            combined = r.stdout + r.stderr
            results.append({"command": cmd, "exit_code": r.returncode, "passed": r.returncode == 0,
                            "log_sha256": hashlib.sha256(combined.encode()).hexdigest(),
                            "log_tail": _scrub(combined) if include_logs else ""})
    caps = capabilities.detect()
    return {
        "_type": "https://in-toto.io/Statement/v1",
        "subject": [{"name": "git-commit", "digest": {"gitCommit": sha}}],
        "predicateType": PREDICATE,
        "predicate": {
            "task": task["id"],
            "image": image,
            "mode": mode,
            "environment": {"os": platform.system(), "arch": platform.machine(), "tags": caps["tags"],
                            "gpus": [g["name"] for g in caps["gpus"]]},
            "results": results,
            "passed": bool(results) and all(r["passed"] for r in results),
            "finished_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        },
    }
