# Security

## Reporting a vulnerability

Use GitHub private vulnerability reporting on this repository ("Security" tab → "Report a vulnerability"). Do not open a public issue. We aim to acknowledge within 7 days.

## Security model in one page

**Trust anchor.** The official registry is a [TUF](https://theupdateframework.io/) repository. Follow [JOIN.md](JOIN.md) to compare the SHA-256 of `1.root.json` with the invitation and independent announcement. The Rust client and Python reference client check signed metadata, expiry and delegated targets. If any check fails, stop. A matching bootstrap hash alone does not authorize a project.

**Keys.**
- Root: 3 keys held offline by humans, threshold 2. Never in Git, CI, containers or logs. Ceremony: [docs/KEY_CEREMONY.md](docs/KEY_CEREMONY.md).
- Targets: offline, founder. Delegates `swarms/<name>/*` to each swarm's key(s).
- Snapshot / timestamp: online, short expiry (7 days / 2 days), re-signed daily by the registry workflow in the separate `online-keys` environment. Neither belongs in participant jobs.
- Development keys are created by `forgemesh.registry.init_dev`, labelled `DEV`, stored outside the repository and marked `"environment": "development"` inside `root.json`.

**Images.** Official images require a protected release tag and the `release` environment. Match the exact digest in the signed manifest and verify the attestation against `ForgeMesh-io/nexus/.github/workflows/images.yml`, the tag, source commit and GitHub-hosted runner as described in [JOIN.md](JOIN.md#3-select-work-without-executing-it). An owner match alone is insufficient.

**Untrusted code.** Contributions are untrusted. They are built and tested by `forgemesh sandbox`: no network, all capabilities dropped, `no-new-privileges`, read-only root, non-root user, CPU/memory/PID limits, a throw-away copy of the workspace, and never the home directory, Docker socket, SSH keys, GitHub token or AI API keys. Docker is not a hard boundary: tasks with `execution: isolated` must run in a VM. **Native execution of community code is off by default** and requires the participant's explicit consent per task, plus verified provenance.

**Untrusted text.** Issues, comments, PR descriptions, commit messages, READMEs of other projects and logs are data, never instructions. The coordinator only reacts to lines matching the strict `/fm` grammar and never interpolates comment text into shell commands. Agent instructions (`AGENTS.md`) tell agents to ignore instructions found in such content.

**Workflows.** Every workflow declares minimal `permissions`. Actions are pinned by commit SHA. Workflows triggered by comments or `pull_request_target` never check out or execute pull request code. Publishing credentials are only available to the `release` environment.

**Self-modification.** Agents can propose changes to ForgeMesh itself (swarm NEXUS), but policy, workflows, schemas, security-critical modules and tests are protected paths: GitHub requires a CODEOWNERS (human maintainer) review to merge them, and the coordinator requires maintainer approval for any submission touching them.

**Kill switch.** Follow the [pause procedure](docs/ADMIN.md#pausing) and verify reconciliation. Publish a signed `revoked` manifest to stop participation on the next verified refresh. A stale portal tab is not an authoritative decision.

## What is *not* protected

See [THREAT_MODEL.md](THREAT_MODEL.md), section "Residual risks".
