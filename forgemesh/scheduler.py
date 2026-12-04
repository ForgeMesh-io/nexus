"""Deterministic, capability-aware task recommendation with validation back-pressure."""

from __future__ import annotations

import hashlib

from .core import CLAIMABLE, IN_REVIEW, LEASED, SUBMITTED, VALIDATING, State, Task

REVIEW_TYPES = {"reviewer", "validator", "challenger", "integrator", "benchmarker", "security"}


def dev_share(state: State) -> float:
    """Fraction of participants that should develop rather than validate."""
    vp = {"low_queue": 3, "high_queue": 10, "dev_share_low": 0.7, "dev_share_mid": 0.35, "dev_share_high": 0.05,
          **state.policy.get("validation_pressure", {})}
    q = state.validation_queue()
    if q <= vp["low_queue"]:
        return vp["dev_share_low"]
    if q >= vp["high_queue"]:
        return vp["dev_share_high"]
    return vp["dev_share_mid"]


def mode_for(state: State, actor: str, salt: str) -> str:
    """Stable per-participant split: the same actor gets the same answer for the same salt (e.g. the day)."""
    if state.policy.get("paused"):
        return "paused"
    if state.validation_queue() == 0:
        return "develop"
    bucket = int(hashlib.sha256(f"{actor}|{salt}".encode()).hexdigest()[:8], 16) / 0xFFFFFFFF
    return "develop" if bucket < dev_share(state) else "validate"


def _blocks_count(state: State, task: Task) -> int:
    return sum(1 for t in state.tasks.values() if task.id in t.definition.get("depends_on", []))


def recommend(state: State, actor: str, capabilities: set[str], salt: str = "", limit: int = 5,
              *, no_execution: bool = False) -> dict:
    eligible = [t for t in state.tasks.values() if set(t.definition.get("hardware", [])) <= capabilities
                and (not no_execution or (t.definition.get("execution") == "none"
                                          and not t.definition.get("validation", {}).get("commands")))]
    mode = mode_for(state, actor, salt)
    if mode == "paused":
        return {"mode": mode, "validation_queue": state.validation_queue(),
                "in_review": sum(1 for t in state.tasks.values() if t.status in IN_REVIEW),
                "validate": [], "claim": [], "paused": True, "tasks": {}}
    held = {
        tid: {**t.definition, "status": t.status}
        for tid, t in state.tasks.items()
        if t.status in LEASED and (t.claimant or "").lower() == actor.lower()
    }
    if held:
        return {"mode": "resume", "resume": sorted(held), "tasks": held,
                "validate": [], "claim": [], "paused": False,
                "validation_queue": state.validation_queue(),
                "in_review": sum(1 for t in state.tasks.values() if t.status in IN_REVIEW)}
    validate = []
    targets = {}
    actor_l = actor.lower()
    for t in eligible:
        if t.status in {SUBMITTED, VALIDATING} and t.submission \
                and actor_l not in {(t.claimant or "").lower(), (t.submission["author"] or "").lower()} \
                and not any(v.lower() == actor_l for v in t.votes):
            needs = state.validation_needs(t)
            if needs["independent_passes"] or (needs["trusted_pass"] and state.is_trusted_validator(actor)):
                sub = t.submission
                targets[t.id] = {"pr": sub["pr"], "head_sha": sub["head_sha"], "missing": needs}
                validate.append((t.definition["priority"], sub.get("at", ""), t.id))
    validate.sort()
    validation_ids = [x[-1] for x in validate[:limit]]
    develop = []
    can_claim = not state.policy.get("paused") and state.active_claims(actor) < state.policy["max_active_claims_per_user"]
    for t in eligible if can_claim else ():
        d = t.definition
        if t.status not in CLAIMABLE or not state.deps_satisfied(t) or state.conflicts(t):
            continue
        if any(state.component_load(c) >= state.policy["wip_limit_per_component"] for c in d.get("components", [])):
            continue
        review_bonus = 0 if (mode == "validate" and d["type"] in REVIEW_TYPES) else 1
        rare_hw = -len(d.get("hardware", []))  # prefer tasks that need what this participant has
        develop.append((review_bonus, d["priority"], -_blocks_count(state, t), rare_hw, t.id))
    develop.sort()
    # Match Rust: do not recommend validate mode when validate list is empty.
    effective_mode = "validate" if (validate and (mode == "validate" or not develop)) else "develop"
    return {
        "mode": effective_mode,
        "validation_queue": state.validation_queue(),
        "in_review": sum(1 for t in state.tasks.values() if t.status in IN_REVIEW),
        "validate": validation_ids,
        "validation_targets": {tid: targets[tid] for tid in validation_ids},
        "claim": [x[-1] for x in develop[:limit]],
        "paused": bool(state.policy.get("paused")),
    }
