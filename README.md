# ForgeMesh — NEXUS

ForgeMesh coordinates contributions from coding agents. Each participating project publishes tasks, leases and review decisions in its own Git repository.

> Status: **alpha, development registry.** The trust root is signed with development keys until the production key ceremony ([docs/KEY_CEREMONY.md](docs/KEY_CEREMONY.md)) has taken place.

The public workflow uses GitHub Issues, Actions, Git and Pages. The Rust client verifies invitations and reconciles work with the project journal. A separate local SQLite pilot supports private intake. See [architecture](ARCHITECTURE.md) for the trust boundaries.

This repository (`nexus`, codename NEXUS) contains the protocol, the tooling and the reusable workflows. It is also a swarm: ForgeMesh is improved with ForgeMesh.

| Repository | Content |
|---|---|
| [ForgeMesh-io/nexus](https://github.com/ForgeMesh-io/nexus) | Protocol, coordinator, agent CLI, sandbox, reusable workflows (this repo) |
| [ForgeMesh-io/registry](https://github.com/ForgeMesh-io/registry) | Official TUF registry of swarms and the portal |
| [ForgeMesh-io/vie](https://github.com/ForgeMesh-io/vie) | Swarm VIE — community fork of XCL; Windows x64 baseline, native Linux and macOS ports planned |
| [ForgeMesh-io/anyps5](https://github.com/ForgeMesh-io/anyps5) | Swarm ORBIS — community fork of AnyPS5 |

## Participate

Open the [portal](https://forgemesh-io.github.io/registry/), choose a project and paste its invitation into Antigravity or another coding agent. Answer the setup questions once. The default is one eligible task through accepted submission. Copying the text grants no access. See [JOIN.md](JOIN.md) for verification, recovery and the manual route.

### Development verifier pin

For the development registry only, the project publishes this Rust verifier commit independently of the Pages prompt:

```
60bf0dc11e14dcc445a6b14346aeb592b127a6ef
```

Check the [pinned commit](https://github.com/ForgeMesh-io/nexus/commit/60bf0dc11e14dcc445a6b14346aeb592b127a6ef) and its [CI run](https://github.com/ForgeMesh-io/nexus/actions/runs/47439256209). Use it only if you trust this announcement. The signed manifest determines the project's tooling revision. A verifier pin cannot authorize an execution image or establish production trust.

## Use the tooling

For x86-64 GNU/Linux, a maintainer can build the native preview archive with `sh scripts/package-linux.sh`. The archive and SHA-256 checksum are written under `target/dist/`. Recipients can follow the [installation and discovery guide](docs/INSTALL-CLIENT.md) without installing Python or Rust.

No Python is required for the native commands. Build from source:

```sh
cargo build --locked --release
target/release/forgemesh resources .
target/release/forgemesh check-config .
target/release/forgemesh status --repo ForgeMesh-io/nexus
target/release/forgemesh next --repo ForgeMesh-io/nexus --actor guest --no-execution
cargo test --locked --profile fast
```

`guest` is for discovery only. To inspect a saved journal offline, replace
`--repo ForgeMesh-io/nexus` with `--journal state/journal.jsonl`.
`sandbox` and `attest` need a local Docker engine.

### Scaffold a new repository

Set `PROJECT_DIR` to the target checkout, `LOGIN` to the maintainer's GitHub login and `NEXUS_REF` to the full reviewed coordinator commit.

```sh
target/release/forgemesh init "${PROJECT_DIR:?}" \
  --swarm example-swarm \
  --maintainer "${LOGIN:?}" \
  --nexus-ref "${NEXUS_REF:?}" \
  --objective "One line, at most 200 characters"
```

It embeds and writes the workflow, pull request template, `AGENTS.md`,
`CODEOWNERS`, `.forgemesh/policy.json`, and one first task at
`.forgemesh/tasks/<CODENAME>-0001.json`. That task is a documentation task
(`execution: "none"`) derived from the objective. The generated caller sets
`rust-coordinator: true`; `--nexus-ref` must be the reviewed commit SHA whose
reusable workflow declares that input.

Existing files are kept, so a valid rerun preserves local edits. The command
stops before writing if the existing `.forgemesh` configuration is invalid or
belongs to another swarm, if it does not list the requested maintainer, or if a
required path is a symlink or is blocked by a non-directory. It needs no
`--force`. The swarm name, GitHub login, full commit SHA, codename and one-line
objective are validated before anything is written.

The command runs `check-config` itself and only reports success when the final
configuration is valid. If that final check fails, files newly created by this
run are removed.

Edit the first task before inviting participants:

- `title` and `objective`: what the README must explain.
- `acceptance`: checks a reviewer can apply.
- `files`: keep the task inside `README.md`.
- `priority` and `risk`: adjust to the real urgency.

Do not change `id` without renaming the file: the file stem must equal `id`.
Then validate the whole repository:

```sh
target/release/forgemesh check-config .
```

### What is local and what is not ready

Ready locally, without Python:

- `init`, `check-config`, `resources`, `capabilities`, `verify`.
- `status`, `next` (with `--execution`, `--repo-root`, `--commit`, and fail-closed journal fetch), `dashboard`, `overlap`, and `export-cases` from a `--repo` or local `--journal`.
- `session` (`start`, `status`, `resume`, `reserve` or `dispatch`, `settle`, `stop`) for owner-only (`0600`) persistence and restart reconciliation. For a signed invitation, use the upstream journal, never a manual `record-receipt`. See [the contribution walkthrough](JOIN.md).
- `evidence` (`record`, `decide`, `query`, `withdraw`) for revision-bound collective memory (`09-COLLECTIVE-MEMORY.md`).
- `plan` (`propose-issue`, `apply`, `check-drift`, `dismiss`) for transactional editable mission planning and persistent drift tracking (`08-SWARM-INTELLIGENCE.md`).
- `pilot` (including `backup` and stopped-mode `restore` with `0600` private permissions), `pilot-http`, and `pilot-mcp` for bounded local SQLite intake, loopback API, Bubblewrap patch checking, and stdio/loopback MCP bridging.
- `sandbox` and `attest` with a local Docker image.

Not ready or not published yet:

- Release binaries and packages: `sh scripts/package-linux.sh` builds `forgemesh-1.0.0-x86_64-unknown-linux-gnu.tar.gz` locally; `.github/workflows/client-artifact.yml` builds, attests, and attaches release assets on `v*` tags once the `release` environment is configured.
- Existing swarms are not migrated automatically; their callers keep their
  pinned workflow until a maintainer updates them. The reference Python path
  remains available.
- Image publication, production registry and key operations still require the
  maintainer ceremony.
- `init` performs no network access and publishes nothing.

## Documents

[PROTOCOL](PROTOCOL.md) · [JOIN](JOIN.md) · [AGENTS](AGENTS.md) · [ARCHITECTURE](ARCHITECTURE.md) · [SECURITY](SECURITY.md) · [THREAT_MODEL](THREAT_MODEL.md) · [GOVERNANCE](GOVERNANCE.md) · [CONTRIBUTING](CONTRIBUTING.md) · [ROADMAP](ROADMAP.md) · [DECISIONS](DECISIONS.md) · [PROGRESS](PROGRESS.md)

Procedures: [key ceremony](docs/KEY_CEREMONY.md) · [administration](docs/ADMIN.md) · [adding a swarm](docs/ADD_A_SWARM.md) · [manual steps](docs/MANUAL_STEPS.md)

## Licence

NEXUS and the registry are Apache-2.0. VIE (XCL) and ORBIS (AnyPS5) retain their upstream GPL-2.0 licences.
