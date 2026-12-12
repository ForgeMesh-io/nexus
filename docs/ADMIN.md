# Administration

Everyday operations for maintainers. All changes go through reviewed PRs unless stated otherwise.

## Tasks

- **Add**: PR adding `.forgemesh/tasks/<ID>.json`. Once the project's coordinator is initialized, draft 0–3 proposals with `forgemesh plan propose-issue . --fetch-issue --repo OWNER/REPO --issue N --base-ref HEAD --path 'docs/**'`. Copy the returned `issue_source` into a decision JSON with an `accept` array (edited mission objects) and a `dismiss` array (IDs). Run `forgemesh plan apply . --check-issue --decision-file DECISION.json`, then `forgemesh check-config .`. Review and commit the admitted task files together. The coordinator sees the batch after the PR lands.
- **Edit**: PR changing the file. The coordinator records the new definition; existing claims stay valid.
- **Cancel / reject / reopen**: comment `/fm cancel <ID> <reason>`, `/fm reject <ID> <reason>`, `/fm reopen <ID>`.
- **Approve** a submission (medium+ risk or protected paths): review the PR, then `/fm approve <ID> <head-sha>`.

If local admission is interrupted and configuration reports an incomplete batch, run `forgemesh plan recover .` from the same checkout before retrying. It rolls back matching files and refuses to remove any changed files. Inspect `git status` after recovery. Keep `.forgemesh/tasks/.admission-pending*` out of commits, and avoid editing or staging task files during admission. This recovery applies to the local workspace; it does not revert a published task or a forge journal.

## Participants

- **Trusted validators**: edit `trusted_validators` in `policy.json`.
- **Abuse**: block the account at organisation level (Settings → Moderation → Blocked users). Their future comments are not visible to the coordinator's queries; past journal entries remain for audit.

## Pausing

Set `"paused": true` in `.forgemesh/policy.json` through the protected change process. Run a full reconciliation and confirm `paused: true` in the published state. New claims are refused; existing work can still be submitted and validated. For an emergency stop, disable the integration and coordinator workflows and cancel outstanding runs. Inspect any writes already sent before resuming. Disabling a workflow does not retract comments or erase pending requests.

## Coordinator

- Logs: Actions → `forgemesh` workflow.
- Force a full re-scan: Actions → `forgemesh` → Run workflow → `full-scan`.
- Rebuild state: derived files are recomputed on every run from `journal.jsonl`.
- **Never** edit or force-push `forgemesh-state` by hand. If the journal must be corrected, append a compensating maintainer event (e.g. `/fm reopen`) instead.
- Local operational views & pilot maintenance: inspect queue state with `forgemesh dashboard --repo <owner/repo>`, detect concurrent submission overlaps via `forgemesh overlap --repo <owner/repo>`, and run online SQLite backups + integrity checks with `echo '{"destination":"/abs/path/backup.db"}' | forgemesh pilot <db> backup`.

### Preparing a case for the public clinic

Use `forgemesh export-cases --repo <owner/repo> --case <ID> --preview` to review one local snapshot. Check the issue, actor names, links, observations and revision for permission to disclose. A maintainer can export the same snapshot with `--approve-digest <sha256>` in place of `--preview`; the case must have a review of the exported head, and any change to the snapshot requires a new approval. This local command does not authenticate the maintainer or publish the file. Land the approved export through the portal's normal review process. Keep preview files private.

## Updating NEXUS in a swarm

1. Pick a reviewed `nexus` commit SHA.
2. Update the reusable workflow reference and `nexus-ref` in the swarm's `.github/workflows/forgemesh.yml`. Verify a real reconciliation.
3. Coordinate the registry's `NEXUS_REF`, signed `nexus_ref` values and published verifier pin. During a staged transition, expect mismatched invitations to close. Follow the [rollout checks](MANUAL_STEPS.md#rust-coordinator-rollout).

## Releasing images

Complete the [production distribution checks](MANUAL_STEPS.md#production-distribution) before signing a `vX.Y.Z` tag. Verify the release assets and both image digests against the source commit and their signing workflows before updating any manifests. A run summary alone does not establish provenance.

## Registry

- Online roles expire quickly (timestamp: 2 days, re-signed daily). The `registry` repository's scheduled workflow refreshes them; if it fails for more than two days, clients stop accepting the registry (fail-safe).
- Publish a manifest: `python dev_registry.py publish <swarm> <manifest.json>` (development); production uses the swarm key on the key holder's machine, then a PR.
