# Deployment evidence

Snapshot: 2026-12-12 UTC. These observations refer to specific revisions. Check the [live registry](https://forgemesh-io.github.io/registry/), default branches and workflow runs before acting. Next steps are in the [roadmap](ROADMAP.md).

| Surface | Evidence | Limit |
|---|---|---|
| Nexus | [Default branch CI at `d7bda4d`](https://github.com/ForgeMesh-io/nexus/actions/runs/47440101661); [Rust tooling at `60bf0dc`](https://github.com/ForgeMesh-io/nexus/actions/runs/47439256209) | A successful build does not publish a release. |
| Isolation | [Candidate CI at `caae6f6`](https://github.com/ForgeMesh-io/nexus/actions/runs/48931534195) exercised Bubblewrap with `NEXUS_TEST_BWRAP=1` and passed 105 Python/parity tests. | This is PR evidence, not the deployed coordinator pin. |
| Public coordination | [NEXUS](https://github.com/ForgeMesh-io/nexus/actions/runs/48929864641) and [VIE](https://github.com/ForgeMesh-io/vie/actions/runs/48928010012) ran on Dec 12. All three callers selected Rust at `60bf0dc11e14dcc445a6b14346aeb592b127a6ef`. | [ORBIS last observed success](https://github.com/ForgeMesh-io/anyps5/actions/runs/47446218256) was Dec 4. Manual dispatch returned HTTP 422 despite an enabled repository setting. |
| Onboarding | [NX-0006](https://github.com/ForgeMesh-io/nexus/pull/11) reached merge; [follow-up](https://github.com/ForgeMesh-io/nexus/pull/12) documented autonomous polling. | The original session needed a reminder. A fresh no-reminder run is unverified. |
| Development registry | [Daily Pages deployment](https://github.com/ForgeMesh-io/registry/actions/runs/48933316313); Rust and Python verified all three public targets in fresh and reused caches. [Pin alignment proposal](https://github.com/ForgeMesh-io/registry/pull/5). | The served development manifests still pointed to `97fbb27` (NEXUS) and `8f0500e` (VIE and ORBIS), with empty image maps. Successful verification alone does not establish caller alignment. |
| Release | A local Linux x86-64 `1.0.0` preview was packaged and extracted. Tag protection and GitHub release immutability were enabled. | No official release observed. The sole configured environment reviewer cannot approve a self-initiated deployment. |
| Scale | [Load simulation](benchmarks/run_load_200.sh): 200 simulated agents, 50 tasks, 50 accepted claims, zero double claims in 3,676 ms. [Workflow audit](docs/audits/NX-0004-workflow-audit.md). | Local bare Git; not hosted throughput, participant count or productivity. |

## Reproduce the local checks

Use a trusted tooling checkout on Linux with Rust, Git, Bubblewrap, Python 3.12 and the hashed dependencies in `docker/requirements.lock`:

```sh
cargo fmt --all --check
NEXUS_TEST_BWRAP=1 cargo test --locked --profile fast
cargo clippy --locked --profile fast --all-targets -- -D warnings
FORGEMESH_REQUIRE_RUST_PARITY=1 FORGEMESH_BIN="$PWD/target/fast/forgemesh" python -m pytest -q
```

See [session recovery](tests/session_walkthrough.rs), [coordination](tests/coordinator.rs), [private intake](tests/pilot.rs), [registry rollback and expiry](tests/verify.rs) and [evidence and planning](tests/evidence_planner.rs). These fixtures do not establish independent review, live provider metering or a measured gain in human time.
