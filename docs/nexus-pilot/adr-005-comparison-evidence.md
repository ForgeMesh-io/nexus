# ADR 005: The blind evaluation sheet is comparison evidence only

**Status:** Accepted for the three-arm trial. **Date:** 2026-11-28. The maintainer delegated the decision.

## Problem

The [three-arm protocol](rehearsals/three-arm.md) needs a quality measure per report. Two questions were open:

- what that measure may be used for;
- who can review when the only maintainer will not review or time reports. The A8 feedback is `Unknown`.

Without an answer, no run can be scored. A loose answer would let a score leak into admission or publication, which the [architecture review](roadmap.md#architecture-review-2026-11-27) rejected.

## Options

| Option | Reason |
| --- | --- |
| No quality measure; report resources only | Cannot show net value. A cheaper arm that produces nothing would look best. |
| Use the evaluation sheet as a general contribution score (admission, ranking, agent count) | Rejected. It is an unvalidated proxy, and a reviewer model can be gamed. Using it would let agents optimise for the grader instead of the project. |
| **Use the sheet only to compare arms, bound to the archived bytes** | **Chosen.** It answers the A9 question and nothing else. |
| Wait for a human reviewer | Correct but unbounded. It stays the preferred reviewer when one consents, as described below. |

## Decision

1. **Scope.** The locked sheet from the [blind review](rehearsals/three-arm.md#blind-review-and-analysis-assessoroperator-only) is evidence for the three-arm comparison only. It never feeds admission, leases, review, publication, ranking, portal content or the number of active agents. No report from the trial is published (`publication_limit: 0`).
2. **Binding.** Each sheet row names an opaque report ID. The private archive maps each ID to the SHA-256 of the original report and its arm. The arm's resource record and the audit of the Nexus ledger are archived once, after the ledger is stopped (`archive` in [trial-budget.py](rehearsals/trial-budget.py)). A sheet counts only if every digest matches the archive. A mismatch, a missing record or an unresolved attribution hold makes the **whole block** `unscored`, as the runner's `deliver` already enforces.
3. **Reviewer, in order of preference.**
   - **Human:** a consenting person who did not generate, facilitate or view any run. The result is labelled `human-reviewed`, and reviewer minutes are measured.
   - **Model:** otherwise, a network-isolated model instance from a different model family than the arms, with a fresh session. It receives only the blind packet: ID, task, text and pinned evidence. The result is labelled `model-reviewed`.
     - The comparison then makes no claim about human review burden. Reviewer minutes are `unknown`, not zero.
     - Operator minutes are still logged.
4. **Unchanged.** All of these rules from the protocol still apply:
   - the budgets, block order and positive-signal rule;
   - "no agent grades its own output";
   - zero-output and partial runs are kept;
   - no rerun replaces a result;
   - the frozen task file stays unread until a qualified runner exists.

## Consequences

- A9 can be scored without the maintainer's time, but a `model-reviewed` result supports a quality claim only. It does not support "less human effort". The release audit must quote the label.
- The decision does not lift the existing block. No runner is qualified yet: OpenCode `steps` failed, and the dual-worker Ministral rehearsal produced no report from one worker. Scored runs still wait for qualification on fictional, isolated data.
- If a project later wants a contribution score for admission, that needs its own ADR and evidence of validity against human judgement.
