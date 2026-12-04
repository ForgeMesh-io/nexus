"""Load and validate a swarm's configuration (.forgemesh/ on the default branch)."""

from __future__ import annotations

import hashlib
import json
import re
from pathlib import Path

import jsonschema

SCHEMAS = Path(__file__).parent / "schemas"


def _schema(name: str) -> dict:
    return json.loads((SCHEMAS / f"{name}.schema.json").read_text())


def validate(obj: dict, name: str) -> None:
    jsonschema.validate(obj, _schema(name), cls=jsonschema.Draft202012Validator)


def resources(root: Path) -> dict[str, dict]:
    path = Path(root) / ".forgemesh" / "resources.json"
    if not path.exists():
        return {}
    raw = json.loads(path.read_text())
    if isinstance(raw, dict) and all(isinstance(question, str) for question in raw.values()):
        for rid, question in raw.items():
            if not re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,39}", rid):
                raise ValueError(f"{path}: invalid resource id {rid!r}")
            if not question.endswith("?") or len(question) > 200 or any(
                ord(c) < 32 or 127 <= ord(c) <= 159 for c in question
            ):
                raise ValueError(f"{path}: resource '{rid}' needs a plain, single-line question")
        return {rid: {"id": rid, "question": question} for rid, question in raw.items()}
    if not isinstance(raw, dict) or raw.get("version") != 1 or not isinstance(raw.get("resources"), list):
        raise ValueError(f"{path}: expected a map of questions or a version 1 resources list")
    out: dict[str, dict] = {}
    for entry in raw["resources"]:
        if not isinstance(entry, dict):
            raise ValueError(f"{path}: invalid resource entry")
        rid = entry.get("id")
        question = entry.get("question")
        if not isinstance(rid, str) or not rid or len(rid) > 48 or not all(c.isalnum() or c in "-_" for c in rid):
            raise ValueError(f"{path}: invalid resource id {rid!r}")
        if not isinstance(question, str) or not question.strip():
            raise ValueError(f"{path}: resource '{rid}' needs a question")
        if rid in out:
            raise ValueError(f"{path}: duplicate resource id '{rid}'")
        out[rid] = entry
    return out


def load(root: Path) -> tuple[dict, list[dict]]:
    """Return (policy, tasks) from <root>/.forgemesh. Raises on any invalid file."""
    base = Path(root) / ".forgemesh"
    policy = json.loads((base / "policy.json").read_text())
    validate(policy, "policy")
    declared_resources = resources(root)
    tasks, ids = [], set()
    fallback = False
    task_dir = base / "tasks"
    pending = task_dir / ".admission-pending"
    if pending.exists() or pending.is_symlink():
        raise ValueError("task admission is incomplete; run `forgemesh plan recover`")
    paths = sorted(task_dir.glob("*.json"))
    for p in paths:
        t = json.loads(p.read_text())
        validate(t, "task")
        if t["swarm"] != policy["swarm"]:
            raise ValueError(f"{p.name}: swarm '{t['swarm']}' does not match policy '{policy['swarm']}'")
        if p.stem != t["id"]:
            raise ValueError(f"{p.name}: file name must be <id>.json")
        if t["id"] in ids:
            raise ValueError(f"duplicate task id {t['id']}")
        ids.add(t["id"])
        reqs = t.get("hardware") or []
        for req in reqs:
            if isinstance(req, str) and req.startswith("resource:"):
                rid = req.split(":", 1)[1]
                if rid not in declared_resources:
                    raise ValueError(f"{t['id']}: undeclared resource {rid}")
        fallback = fallback or (not reqs and not t.get("depends_on") and t.get("execution") == "none")
        tasks.append(t)
    if pending.exists() or pending.is_symlink() or paths != sorted(task_dir.glob("*.json")):
        raise ValueError("task files changed or admission is incomplete; retry or run `forgemesh plan recover`")
    if declared_resources and not fallback:
        raise ValueError("swarm with private resources needs at least one independent task without private resources or code execution")
    for t in tasks:
        for d in t.get("depends_on", []):
            if d not in ids:
                raise ValueError(f"{t['id']}: unknown dependency {d}")
    _check_cycles(tasks)
    return policy, tasks


def _check_cycles(tasks: list[dict]) -> None:
    deps = {t["id"]: t.get("depends_on", []) for t in tasks}
    done, stack = set(), set()

    def visit(n):
        if n in stack:
            raise ValueError(f"dependency cycle through {n}")
        if n in done:
            return
        stack.add(n)
        for d in deps[n]:
            visit(d)
        stack.discard(n)
        done.add(n)

    for n in deps:
        visit(n)


def digest(obj: dict) -> str:
    return hashlib.sha256(json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def config_events(policy: dict, tasks: list[dict], journal: list[dict], now: str) -> list[dict]:
    """Events needed to bring the journal's view of the configuration up to date."""
    current_policy, current_tasks = None, {}
    for e in journal:
        if e["kind"] == "policy":
            current_policy = e["policy"]
        elif e["kind"] == "task":
            current_tasks[e["task"]["id"]] = e["task"]
    out = []
    if current_policy != policy:
        out.append({"id": f"cfg:policy:{digest(policy)[:16]}:{len(journal)}", "kind": "policy", "time": now,
                    "actor": "@system", "policy": policy})
    for t in tasks:
        if current_tasks.get(t["id"]) != t:
            out.append({"id": f"cfg:task:{t['id']}:{digest(t)[:16]}:{len(journal)}", "kind": "task", "time": now,
                        "actor": "@system", "task": t})
    return out
