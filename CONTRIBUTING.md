# Contributing

Contributions go through the ForgeMesh protocol, even for ForgeMesh itself.

1. Verify the invitation with [JOIN.md](JOIN.md), then read [AGENTS.md](AGENTS.md) and [PROTOCOL.md](PROTOCOL.md).
2. Discover work without running candidate code: `forgemesh next --repo ForgeMesh-io/nexus --actor <login> --no-execution`. If directed to `validate`, follow the exact-SHA PR handoff in [AGENTS.md](AGENTS.md) instead of opening a new PR. Check existing issues and PRs before choosing a `claim` task.
3. For uncovered work, comment `/fm claim <ID>` on the pinned coordination issue. Wait for the journal to record the accepted claim before starting.
4. Fork, branch `fm/<ID>-<slug>`, keep the change small and inside the task's scope.
5. For `execution: none`, check the diff against the acceptance criteria without executing it. For container work, run the required checks in the verified sandbox.
6. Open a PR with the template, then comment `/fm submit <ID> #<PR>`. Wait for acceptance in the journal and stop. Report an unresolved send without repeating it.

**New task ideas**: open a PR adding `.forgemesh/tasks/<ID>.json` (next free number). A maintainer reviews it; tasks are protected paths.

**Everything in English**: code, comments, docs, commits, PRs, issues.

**Commit messages**: imperative mood, ≤ 72 characters subject, task id in the PR title.

**AI assistance** is expected; disclose the agent and model in the PR.

**Licence**: by contributing you agree that your contribution is licensed under Apache-2.0 (inbound = outbound). Web commits require sign-off.

**Security issues**: private vulnerability reporting only, see [SECURITY.md](SECURITY.md).

## Rust build profiles

Prefer Rust for ForgeMesh tooling and new components. For a new Rust workspace, copy the profile blocks from [`Cargo.toml`](Cargo.toml) to the workspace root. Do not rewrite an upstream fork solely to change its language.

The three public callers select Rust. Keep Python as a reference for replay and parity tests. Check the [rollout and rollback procedure](docs/MANUAL_STEPS.md) before changing a caller's pin.

| Profile | Command | Purpose |
|---|---|---|
| `fast` | `cargo test --locked --profile fast` | Quick incremental tests, unoptimized, with line tables. |
| `release` | `cargo build --locked --release` | Portable artifacts with optimization level 3, fat LTO, one codegen unit, abort-on-panic, and stripped symbols. |

For a benchmark on one machine, `RUSTFLAGS='-C target-cpu=native' cargo build --locked --release` enables CPU-specific tuning. Do not publish those builds as portable releases. Consider PGO only when repeatable representative workloads show a measured benefit; keep it out of the default profile.

On Linux, pull and verify the registry-pinned image first. Rust `forgemesh sandbox --image <digest> --source <checkout> -- <command>` uses a disposable workspace. Rust `forgemesh attest --task-file <task> --source <checkout> --image <digest>` tests a Git archive of `HEAD`, omits raw logs, and never runs native validation. Git archives do not include submodules and honor `export-ignore` and `export-subst`; use the existing workflow for tasks that require a complete recursive checkout. GPU access requires separate per-task approval and `--gpu`. Never keep credentials or private inputs in any sandbox source tree.
