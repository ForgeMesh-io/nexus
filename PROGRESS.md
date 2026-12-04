# Progress

Updated: 2026-12-04. Only facts that were checked locally are listed.

## Done

| Item | Evidence |
|---|---|
| Core state machine & P0/P1/origin-main coordination parity (`max_active_claims_per_user = 1`, case-insensitive single-lease invariant, fail-closed HTTP 401/403/404 journal fetch, `validation_needs`, `validation_queue`, `validation_targets`, `--no-execution`, `paused`/`resume` contract, duplicate reply guard) | `cargo fmt --all -- --check`, `cargo clippy --offline --locked --profile fast --all-targets -- -D warnings`, `cargo test --offline --locked --profile fast -- --skip pilot_patch_checks_scope_and_isolation_in_bubblewrap` (68 passed), `FORGEMESH_REQUIRE_RUST_PARITY=1 pytest -q` (105 passed) |
| Release `1.0.0` Linux packaging & workflow triggers | `sh scripts/package-linux.sh` built `forgemesh-1.0.0-x86_64-unknown-linux-gnu.tar.gz` (`forgemesh 1.0.0`, SHA-256 verified); `.github/workflows/client-artifact.yml` publishes attested release assets on `v*` tags |
| Bounded native session (D7/D8) | Signed repository binding, local resource declarations, optional action and wall-clock limits, and reserve/dispatch/settle (`tests/session_walkthrough.rs`, 7 passed). |
| Private bounded intake pilot (`pilot`, `pilot_patch`, `pilot_github`, `pilot_http`, `pilot_mcp`, `pilot_cli`) | SQLite `0600` ledger with idempotency, clock-regression guard, atomic `VACUUM INTO` backup + restore (`tests/pilot.rs`, 4 passed; `pilot_patch_checks_scope_and_isolation_in_bubblewrap` skipped in nested container sandbox) |
| Revision-bound collective memory (`evidence`) & issue planning (`plan`) | Whole-observation digest binding, commit/blob checks, GitHub issue snapshot and repository binding, batch pre-validation, drift suggestions (`tests/evidence_planner.rs`, 7 passed; `tests/github_http.rs`, 2 passed). |
| Projections & coordination helpers (`dashboard`, `overlap`, `export-cases`, lease reminders) | Schema-validated dashboard, active-submission overlaps, lease reminders, and case exports (`tests/coordinator_features.rs`, 3 passed). |
| Workflow security hardening (`NX-0004`) & 200-agent load benchmark (`NX-0005`) | Audit report at `docs/audits/NX-0004-workflow-audit.md`; 40-agent CI tests (`tests/coordinator.rs`, 6 passed) and 200-agent bare-Git load simulation (`benchmarks/run_load_200.sh`: 50 accepted claims, 0 double claims in 3,676 ms). |
| Committed-tree attestation boundary (`src/sandbox.rs`) & TUF verifying client (`src/verify.rs`) | Exports committed `HEAD` via `git archive`, bounds output, checks HTTPS/loopback and version-floor rollback + expired-timestamp rejection (`tests/sandbox.rs`, 1 passed; `tests/verify.rs`, 9 passed). |
| Static portal (`registry/`) | `python3 -m unittest` (3 passed) and `node --test test_portal.cjs` (9 passed). |
| Swarm configurations | NEXUS (8 tasks), VIE (12 tasks on `main`), and ORBIS (14 tasks) checked with `forgemesh 1.0.0 check-config`. |

## Remaining human / external gates (not automatable)

- Publishing the attested/signed release binary archive, pinned commit SHAs in docs/caller workflows, signed TUF manifest, GitHub App repository installation/uninstallation qualification, and live branch protection rules on GitHub.
- Production offline key ceremony (`docs/KEY_CEREMONY.md`), key holders (`docs/MANUAL_STEPS.md`), and production registry cutover.
- Live multi-turn external provider harness sessions beyond local simulation and independent external volunteer onboarding without operator coaching (`docs/blueprint/16-DEVELOPER-EXPERIENCE.md`).
- Recruiting an independent human blind assessor and running the frozen three-arm comparison (`docs/blueprint/15-EVALUATION-AND-BENCHMARKS.md`).
- Real Windows hardware execution of `NX-0008` capability detection (offline PowerShell/CIM parser unit-tested in `src/capabilities.rs`).
