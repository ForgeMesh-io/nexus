"""Cross-language differential checks between the Python reference and Rust binary (D8 / Migration Step 4)."""

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "tests" / "fixtures" / "replay-v1.json"


def _rust_binary() -> Path | None:
    if env := os.environ.get("FORGEMESH_BIN"):
        p = Path(env)
        return p if p.is_file() else None
    for profile in ("fast", "debug", "release"):
        candidate = ROOT / "target" / profile / "forgemesh"
        if candidate.is_file():
            return candidate
    return None


def _run_py(*args: str) -> dict:
    proc = subprocess.run(
        [sys.executable, "-m", "forgemesh", *args],
        cwd=ROOT, capture_output=True, text=True, check=True,
    )
    return json.loads(proc.stdout)


def _run_rs(binary: Path, *args: str) -> dict:
    proc = subprocess.run(
        [str(binary), *args],
        cwd=ROOT, capture_output=True, text=True, check=True,
    )
    return json.loads(proc.stdout)


def _require_rust() -> Path:
    binary = _rust_binary()
    if binary is None:
        if os.environ.get("FORGEMESH_REQUIRE_RUST_PARITY") == "1":
            pytest.fail("Rust forgemesh binary not found")
        pytest.skip("Rust forgemesh binary not built")
    return binary


def test_python_and_rust_replay_match_on_status_and_next(tmp_path):
    binary = _require_rust()
    fixture = json.loads(FIXTURE.read_text())
    journal = tmp_path / "journal.jsonl"
    journal.write_text("".join(json.dumps(ev) + "\n" for ev in fixture["events"]))

    py_status = _run_py("status", "--journal", str(journal))
    rs_status = _run_rs(binary, "status", "--journal", str(journal))
    assert rs_status["paused"] == py_status["paused"]
    assert rs_status["tasks"] == py_status["tasks"]

    for actor in ("alice", "bob", "carol", "dave"):
        py_next = _run_py("next", "--journal", str(journal), "--actor", actor, "--capability", "os:linux", "--capability", "tool:docker")
        rs_next = _run_rs(binary, "next", "--journal", str(journal), "--actor", actor, "--capability", "os:linux", "--capability", "tool:docker")
        for key in ("mode", "paused", "validation_queue", "in_review", "validate", "validation_targets", "claim"):
            assert rs_next[key] == py_next[key], f"mismatch for {actor}.{key}"


def test_python_and_rust_check_config_and_paused_match(tmp_path):
    binary = _require_rust()
    task_count = len(list((ROOT / ".forgemesh/tasks").glob("*.json")))
    assert task_count > 0
    for cmd in ([sys.executable, "-m", "forgemesh", "check-config", "."], [str(binary), "check-config", "."]):
        proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=True)
        assert proc.stdout.strip() == f"OK: swarm 'nexus', {task_count} task(s)"

    journal = tmp_path / "paused.jsonl"
    events = [
        {"id": "e0", "kind": "policy", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "policy": {"swarm": "nexus", "maintainers": ["boss"], "paused": True}},
        {"id": "e1", "kind": "task", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "task": {"id": "NX-0001", "type": "developer", "priority": 1, "risk": "low"}},
    ]
    journal.write_text("".join(json.dumps(ev) + "\n" for ev in events))
    py_next = _run_py("next", "--journal", str(journal), "--actor", "carol", "--capability", "os:linux")
    rs_next = _run_rs(binary, "next", "--journal", str(journal), "--actor", "carol", "--capability", "os:linux")
    assert py_next["mode"] == rs_next["mode"] == "paused"
    assert py_next["claim"] == rs_next["claim"] == []
    assert py_next["validate"] == rs_next["validate"] == []

    val_journal = tmp_path / "validate.jsonl"
    val_events = [
        {"id": "e0", "kind": "policy", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "policy": {"swarm": "nexus", "maintainers": ["boss"], "validation_pressure": {"dev_share_low": 0}}},
        {"id": "e1", "kind": "task", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "task": {"id": "NX-0001", "type": "developer", "priority": 1, "risk": "low"}},
        {"id": "e2", "kind": "claim", "actor": "alice", "time": "2026-01-01T00:01:00Z", "task": "NX-0001"},
        {"id": "e3", "kind": "submit", "actor": "alice", "time": "2026-01-01T00:02:00Z", "task": "NX-0001",
         "submission": {"pr": 1, "head_sha": "a" * 40, "author": "alice"}},
    ]
    val_journal.write_text("".join(json.dumps(ev) + "\n" for ev in val_events))
    py_val = _run_py("next", "--journal", str(val_journal), "--actor", "bob", "--capability", "os:linux", "--capability", "tool:docker")
    rs_val = _run_rs(binary, "next", "--journal", str(val_journal), "--actor", "bob", "--capability", "os:linux", "--capability", "tool:docker")
    assert py_val["mode"] == rs_val["mode"] == "validate"
    assert py_val["validate"] == rs_val["validate"] == ["NX-0001"]
    assert py_val["validation_targets"] == rs_val["validation_targets"]
    assert py_val["claim"] == rs_val["claim"] == []

    ro_journal = tmp_path / "readonly.jsonl"
    ro_events = [
        {"id": "e0", "kind": "policy", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "policy": {"swarm": "nexus", "maintainers": ["boss"]}},
        {"id": "e1", "kind": "task", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "task": {"id": "NX-0001", "type": "developer", "priority": 1, "risk": "low", "execution": "container"}},
        {"id": "e2", "kind": "task", "actor": "@system", "time": "2026-01-01T00:00:00Z",
         "task": {"id": "NX-0002", "type": "documentation", "priority": 2, "risk": "low", "execution": "none"}},
    ]
    ro_journal.write_text("".join(json.dumps(ev) + "\n" for ev in ro_events))
    py_ro = _run_py("next", "--journal", str(ro_journal), "--actor", "alice", "--no-execution")
    rs_ro = _run_rs(binary, "next", "--journal", str(ro_journal), "--actor", "alice", "--no-execution")
    assert py_ro["claim"] == rs_ro["claim"] == ["NX-0002"]
