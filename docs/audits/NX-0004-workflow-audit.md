# NX-0004 — GitHub Actions & Workflow Security Audit

Audited workflows: `.github/workflows/coordinator.yml`, `.github/workflows/forgemesh.yml`, `templates/swarm/.github/workflows/forgemesh.yml`, `.github/workflows/images.yml`, `.github/workflows/ci.yml`, and `registry/.github/workflows/pages.yml`.

## Summary Table

| Check | Status | Notes |
|---|---|---|
| Explicit minimal `permissions: {}` at workflow root | Pass | Every workflow declares top-level `permissions: {}` or read-only `contents: read` (`ci.yml`). |
| Third-party actions pinned by full 40-char commit SHA | Pass | `actions/checkout`, `actions/setup-python`, `docker/build-push-action`, `actions/attest-build-provenance`, `actions/upload-pages-artifact`, `actions/deploy-pages` are all SHA-pinned. |
| Untrusted `pull_request_target` checkout avoidance | Pass | `coordinator.yml` only checks out the default branch + pinned `nexus-ref`; `pull_request_target` (`closed`, `synchronize`) inspects API metadata only. |
| No comment-body / title shell interpolation (`${{ github.event.comment.body }}`) | Pass | Comments are fetched via GitHub REST API inside Rust/Python, never expanded into shell scripts. |
| No token written to `.git/config` on disk | Fixed | `coordinator.yml` previously wrote `x-access-token:${GH_TOKEN}@github.com` into `state/.git/config`. Replaced with plain HTTPS remote + in-memory `GIT_CONFIG_COUNT`/`http.extraheader`. |
| Bare `/fm` trigger routing (`issue_comment`) | Fixed | `forgemesh.yml` and `templates/swarm/.github/workflows/forgemesh.yml` checked `contains(..., '/fm ')`, dropping bare `/fm`. Updated to `contains(..., '/fm')` so invalid commands receive syntax feedback. |
| Manual `workflow_dispatch` on `images.yml` | Fixed | `test` was gated exclusively on `refs/tags/v*`, causing `build` (`needs: test`) to skip on `workflow_dispatch`. Added `|| github.event_name == 'workflow_dispatch'`. |
| Pinning & bind isolation on `registry` portal build | Fixed | `registry/.github/workflows/pages.yml` now fails closed if `vars.NEXUS_REF` is unset, binds the self-check HTTP server strictly to `127.0.0.1`, and iterates dynamically over `swarms.json`. |
| `actionlint` static workflow verification in CI | Pass | `.github/workflows/ci.yml` downloads checksum-verified `actionlint v1.7.7` and lints all workflows and swarm templates. |
| GitHub branch/tag rulesets & `release` environment reviewers | Human gate | Repository-side rulesets protecting `main`, `v*` tags, and `online-keys`/`release` environment approvals must remain configured in GitHub Settings by the maintainer. |
