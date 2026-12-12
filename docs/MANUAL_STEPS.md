# Operator checks

Use the effective GitHub rules and the deployed revision as evidence. Record public run links and commit IDs, never private session data, keys or tokens. A project with one maintainer can run discovery, coordination, CI and registry renewal unattended.

## Founder, once

- [ ] Run the production key ceremony ([KEY_CEREMONY.md](KEY_CEREMONY.md)); replace the development anchor everywhere.
- [ ] With a single custodian, keep three root keys on separate offline devices and document the arrangement in `SECURITY.md`. The signature threshold stays at two. Distribute custody when independent holders become available.
- [ ] Organisation: keep 2FA required; review members and outside collaborators quarterly.
- [ ] Create a `maintainers` team when there is more than one maintainer and switch CODEOWNERS to it.
- [ ] Verify the [release controls](#production-distribution) before creating or dispatching a tag.

## Every swarm repository

- [ ] Inspect `gh api repos/OWNER/REPO/rules/branches/BRANCH`. Block deletion and force pushes, require a PR and owner review, dismiss stale approvals and require strict CI tied to GitHub Actions (app `15368`) in a ruleset without bypasses. Confirm job names on real PRs. A missing run blocks integration.
- [ ] Keep blanket approval and last-push review until the [governance policy](../GOVERNANCE.md) and workflow are deployed and the forge rejects direct and queued merges without the same evidence. An unowned path or a green build alone cannot authorize a merge. Protected changes stay under owner review. An author cannot supply independent evidence through a second session or account.
- [ ] Ruleset on `forgemesh-state`: block deletion and force push (the coordinator pushes fast-forward only).
- [ ] Settings → Actions → General: "Read repository contents" default token permission; do not allow Actions to approve pull requests; require approval for workflows from first-time contributors (all outside contributors for sensitive swarms).
- [ ] Secret scanning, push protection, Dependabot alerts, private vulnerability reporting: enabled.
- [ ] Create and pin the "ForgeMesh coordination" issue.
- [ ] Confirm that the generated `.github/workflows/forgemesh.yml` pins both `uses` and `nexus-ref` to the same reviewed commit. For the Rust path, confirm `rust-coordinator: true`.

## Rust coordinator rollout

- All three public callers select Rust. Roll out a new revision one project at a time. Match the reusable workflow, `nexus-ref`, signed manifest and Pages tooling revision. Verify the first run, including task decisions and replies, before changing another caller.
- To roll back, remove `rust-coordinator: true` or restore the previous caller pins. Keep the `forgemesh-state` branch intact. The Python coordinator can replay the Rust journal; do not rewind it to undo a config or task decision.

## Public onboarding checks

`NX-0006` is complete. Discover current work with `forgemesh next --repo ForgeMesh-io/nexus --actor guest --no-execution`. An empty result ends the rehearsal. Read-only contributions do not need an image. With development keys, require explicit opt-in during setup.

1. Copy the project invitation from the public portal into a fresh Antigravity session. Follow [JOIN.md](../JOIN.md). Answer setup once. Record the accepted claim, PR head, submission decision and stop reason. Count any reminders. A pending action permits reconciliation only.
2. Track subsequent independent votes, integration and the journal's `MERGED` observation separately. If a review is unavailable, leave the submission pending. The contributor stops after one accepted submission.

## Production distribution

1. Restrict creation of `v*` tags and deny updates and deletion. Verify immutable releases. Limit the `release` environment to `v*` tags with admin bypass disabled. With **Prevent self-review**, a sole reviewer who starts the run cannot approve it. Resolve this conflict under the protected release policy before tagging. Do not dispatch a tag as a workaround.
2. Use a reviewed mainline commit matching the package version. Require CI on that commit. Verify the Linux archive and both OCI attestations against the expected workflow, tag, commit and subject digest. Confirm the images can be pulled anonymously. See [client installation](INSTALL-CLIENT.md).
3. Publish the verifier commit independently of Pages. Have the registry signer pin the reviewed `nexus_ref` and immutable image digests, then verify the signed manifest with new and existing caches. Production onboarding also requires the offline ceremony. A release tag alone never establishes registry trust.

## Registry

- [ ] Create the `online-keys` environment on `registry` (deployment branches: `main` only, no required reviewers so the daily re-signing is never blocked) and store the online keys (`snapshot`, `timestamp`) as its secrets `SNAPSHOT_KEY` and `TIMESTAMP_KEY`. Set the repository variable `NEXUS_REF` to the pinned nexus commit.
- [ ] Set the public registry variable `REGISTRY_ANCHOR_SHA256` from the independent announcement. Check the offline signatures in the read-only `test` job. Change this pin only when establishing a new trust domain.
- [ ] Check the daily refresh and compare the served files with the verified build inventory. Timestamp metadata expires after two days. Check invitation expiry in an already open browser tab.

## ORBIS

- [ ] Keep invitations and integration closed until a successful coordinator run publishes fresh state. If dispatch returns HTTP 422 despite enabled API settings, check the signed-in fork Actions page for a reactivation banner. If unresolved, send the UTC time, workflow ID and GitHub request ID to GitHub Support.
- [ ] Decide which upstream PR clusters to integrate first (see `FORGEMESH.md` in the fork).
- [ ] Before proposing anything upstream: read upstream's contribution and AI-disclosure rules, propose one change at a time, never in bulk.

## VIE

- [ ] Follow the [XCL fork transition](superpowers/plans/2026-11-25-vie-xcl-fork.md) and [VIE legal rules](https://github.com/ForgeMesh-io/vie/blob/main/LEGAL.md). Keep SDK material, keys, firmware, game files and leaked material out of the repository and tasks.
