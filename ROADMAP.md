# Nexus roadmap

This is the delivery plan. [Progress](PROGRESS.md) records observations; the [Master Blueprint](docs/blueprint/NEXUS-MASTER-BLUEPRINT.md) describes the longer-term design. Close a milestone with reproducible evidence, not a completion percentage.

| Priority | Deliverable | Exit check |
|---|---|---|
| 1 | Consistent discovery | Verify all three signed targets in fresh and existing caches. Match each caller, tooling pin and Pages revision. Withhold invitations independently on missing, paused or stale state. Confirm daily renewal and a live Pages refresh. |
| 2 | One autonomous contribution | Admit one useful `execution: none` task. Paste the live invitation into Antigravity, answer setup once and observe one claim, one PR and one accepted submission without a reminder. Reconnect after a lost response: no duplicate send, lease or second mission. Record blockers and empty queues. |
| 3 | Continuous maintenance | Reconcile PR changes on command and schedule. Exercise concurrent claims, pause, quota, restart, stopped restore and isolation in CI. Detect policy, task and caller drift. Keep proposals separate from publication; automation never supplies an independent vote. |
| 4 | Production distribution | Check the version tag against the tested source, install from a verified archive on clean Linux x86-64, verify client and image provenance, and reject replacement assets. Complete [offline trust setup](docs/KEY_CEREMONY.md), publish digest pins, verify expiry and rehearse rollback without rewinding the journal. Only then announce production availability. |
| 5 | Consumer projects | VIE: preserve Windows x64, then demonstrate a synthetic workload natively on each target OS. ORBIS: restore Actions, observe fresh reconciliation, then triage one upstream cluster on `forgemesh` with attribution. A successful build alone proves neither runtime support nor acceptance. |
| 6 | Measured reuse and scale | Compare reviewed evidence with no-memory and lexical baselines on disjoint revisions. Measure replay time and contention before compaction or sharding. Require recoverable checkpoints and replay parity. Qualify third-party delegation and revocation before federation. |

## Delivery rules

- Prefer automatic checks that can stop a bad operation: locked builds, replay parity, stale-state refusal, exact-head validation, provenance and recovery tests. Keep the public Git workflow usable without a hosted model, daemon or database.
- A project outage suspends that project. A verifier failure stops the session. A pending write permits reconciliation only. Roll back by restoring a tested caller pin and publishing newer signed metadata, never by rewriting history.
- Track research separately under the [evaluation protocol](docs/blueprint/15-EVALUATION-AND-BENCHMARKS.md). Preserve frozen inputs, interrupted trials and unscored blocks. Simulated load and model judgments do not measure human effort. Defer claims of savings until the required evidence exists.
