# Progress

Updated: 2026-12-01. Only facts that were checked locally are listed.

## Done

| Item | Evidence |
|---|---|
| Core state machine & P0/P1 coordination hardening (default `max_active_claims_per_user = 1` across `core`, `scaffold`, `policy.schema.json`; case-insensitive single-lease invariant enforced across `claim`, `pr_closed`, `vote fail`, and legacy `limit: 2 -> 1` transitions; fail-closed HTTP 401/403/404 journal fetch; execution-mode filtering & explicit `execution: "none"` read-only review instructions; coordinator `<!-- fm:... -->` duplicate reply guard) | `cargo fmt --all --check`, `cargo clippy --offline --locked --profile fast --all-targets -- -D warnings`, `cargo test --offline --locked --profile fast` (`tests/coordinator.rs`, `tests/read_only.rs`, unit `journal_fetch_tests`) |
| Bounded native session (D7/D8) | Signed repository binding, local resource declarations, optional action and wall-clock limits, and reserve/dispatch/settle. Loopback HTTP verifies durable reservation before POST, actor mismatch and restart after a dropped response; a bare Git rehearsal verifies concurrent reservation, deduplication and exact PR-head refusal (`tests/session_walkthrough.rs`, binary unit tests). |
| Private bounded intake pilot (`pilot`, `pilot_patch`, `pilot_github`, `pilot_http`, `pilot_mcp`, `pilot_cli`) | SQLite `0600` ledger with `(project_id, actor_id, request_id)` idempotency, clock-regression guard, atomic `VACUUM INTO` backup inside private `0700` staging dir with `0600` + `integrity_check`/`foreign_key_check` BEFORE replace, symlink rejection, and stopped-mode `restore` (`tests/pilot.rs`, 5 passed) |
| Revision-bound collective memory (`evidence`) & issue planning (`plan`) | Whole-observation digest binding, commit/blob checks, GitHub issue snapshot and repository binding, batch pre-validation across policy/schema/DAG/base/pause/capacity, and bounded drift suggestions (`tests/evidence_planner.rs`, `tests/github_http.rs`). |
| Projections & coordination helpers (`dashboard`, `overlap`, `export-cases`, lease reminders) | Schema-validated dashboard, active-submission overlaps and lease reminders. Case exports require approval of the preview digest and a review of the exported head (`tests/coordinator_features.rs`). |
| Workflow security hardening (`NX-0004`) & 200-agent load benchmark (`NX-0005`) | Audit report at `docs/audits/NX-0004-workflow-audit.md`; `GIT_CONFIG_COUNT` transient auth, 40-agent CI tests (`tests/coordinator.rs`), and 200-agent bare-Git load simulation (`examples/bench_200_agents.rs`) |
| Committed-tree attestation boundary (`src/sandbox.rs`) & TUF verifying client (`src/verify.rs`) | Exports committed `HEAD` via `git archive`, bounds stdout/stderr streaming in memory, rejects submodules/Docker socket mounts, HTTPS/loopback check, persistent version-floor rollback protection (`tests/sandbox.rs`, `tests/verify.rs`) |
| Disposable repository CLI walkthrough & static portal (`registry/site/`) | `tests/session_walkthrough.rs::disposable_repo_end_to_end_walkthrough_via_cli` (TUF `verify`, `init`, `check-config`, coordinator, `next` without Docker, `session`, ambiguous command, unregistered fork rejection, double-claim block, PR close & clean release); `registry/site/` JS & Python suites |
| Swarm configurations | NEXUS, VIE, and ORBIS checked with `forgemesh check-config` |

## Remaining human / external gates (not automatable)

- Publishing the attested/signed release binary archive, pinned commit SHAs in docs/caller workflows, signed TUF manifest, GitHub App repository installation/uninstallation qualification, and live branch protection rules on GitHub.
- Production offline key ceremony (`docs/KEY_CEREMONY.md`), key holders (`docs/MANUAL_STEPS.md`), and production registry cutover.
- Live multi-turn external provider harness sessions beyond local simulation and independent external volunteer onboarding without operator coaching (`docs/blueprint/16-DEVELOPER-EXPERIENCE.md`).
- Recruiting an independent human blind assessor and running the frozen three-arm comparison (`docs/blueprint/15-EVALUATION-AND-BENCHMARKS.md`).
- Real Windows hardware execution of `NX-0008` capability detection (offline PowerShell/CIM parser unit-tested in `src/capabilities.rs`).
