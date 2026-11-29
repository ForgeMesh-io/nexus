# Bounded Nexus pilot: acceptance record

**Status (2026-11-27): installable alpha; one live report published and reconciled; no public release.** See the [live evidence](#live-publication-2026-11-27) and [remaining release gates](roadmap.md).

## What the evidence covers

| Requirement | Evidence and result | Boundary |
| --- | --- | --- |
| Opt-in and actual task scope | **Local observed:** initialization and enrolment are operator-only. Discovery returns a maintainer-selected existing issue and exact revision. [Ledger tests](../../tests/test_pilot.py). **Simulated:** the publisher rechecks consent, assignees and up to two timeline pages before dispatch. An open cross-referenced PR, a linked PR on page two, a full two-page timeline or a malformed response blocks publication without spending the grant. The same grant can publish when a later preflight clears, and reconciliation reads comments only ([ADR 002](adr-002-repository-consent.md), [ADR 003](adr-003-need-discovery.md), [publisher tests](../../tests/test_pilot_github.py)). **Live, read-only:** `propose` read the fork's committed consent, offered #1 and added zero ledger tasks. | Operator `add-task` does not verify GitHub consent. Proposals are not ranked. PR checks cover only visible signals before dispatch; GitHub reads and POST are not atomic. CI failures are not used as signals. |
| One active lease per owner, expiration, bounded intake and zero agents | **Local observed:** concurrent attempts at the same task or last active slot; identity aliases; expired lease fencing; task, enrolment and attempt ceilings; zero-budget configuration. [Ledger](../../tests/test_pilot.py), [CLI](../../tests/test_pilot_cli.py). | Capacity is operator-set at initialization; no dynamic budget allocator. One task per issue and exact retries do not detect semantic duplicates across issues or outside Nexus. |
| Independent check and right to reject | **Local observed:** exact report digest, distinct enrolled owner, final review decision, maintainer preview and role-gated approval. Patch tasks ([ADR 004](adr-004-patch-artifact.md), [patch tests](../../tests/test_pilot_patch.py)): a unified diff is checked in Bubblewrap at the pinned commit (no network, `.git`-free tree). Changes outside the task's paths, symlinks, modes, renames, binaries and non-applying diffs are refused. Reviewers see only checked patches, and publication requires `patch` consent. **Rehearsal observed** through the installed CLI and the loopback API, on a fresh ledger with the real `FRGMesh/anyps5` commit `8cfc7e6`: slot held while awaiting check, review or maintainer (`429 capacity`); `not_checked` before the check; in-scope patch checked in 0.89 s; `decline` idempotent and final; out-of-scope patch rejected and slot freed ([output](rehearsals/patch_capacity.out)). **Real agent patch (observed):** see *Real agent patch* below. [Ledger](../../tests/test_pilot.py), [CLI](../../tests/test_pilot_cli.py), [MCP](../../tests/test_pilot_mcp.py). | Human identities and evidence quality require independent human verification. No candidate code execution, build or test of patched code, PR, merge or automatic evaluation. Patches are not yet posted on GitHub. |
| Separate identities, minimal authority and retirement | **Local observed:** four participant operations on loopback, no operator routes or GitHub token needed; invalid origins, headers and inputs refused. In an opt-in Bubblewrap test the bridge runs as UID/GID 65534, cannot see the ledger, and completes the MCP workflow. Revocation and emergency stop persist. [HTTP](../../tests/test_pilot_http.py), [MCP](../../tests/test_pilot_mcp.py), [CLI](../../tests/test_pilot_cli.py). | Sandbox evidence is for the bridge, not arbitrary harness processes or remote deployments. Host isolation still has to be configured. Nexus cannot revoke pre-existing, unrelated GitHub rights. |
| Backpressure, durability and audit | **Local observed:** with a slot occupied, 24 further claim requests across eight client workers receive `429 capacity`; the original lease and single claim audit event survive. Reports waiting for review or for the maintainer's decision hold their admission slot: new claims return `capacity` until a report is authorized, declined, rejected or withdrawn. A maintainer `decline` is final and idempotent, and a later `authorize` returns `not_validated`. Tests cover transaction rollback and restore into a new database with matching audit, revocation and stop. [HTTP](../../tests/test_pilot_http.py), [CLI](../../tests/test_pilot_cli.py), [ledger](../../tests/test_pilot.py). | Scripted contention, not a throughput or hostile-network benchmark. The local audit is not tamper-proof against an operator. Old backups must not resume remote publication. |
| Authorized publication and reconciliation | **Live observed:** one authorized [bot comment](https://github.com/FRGMesh/anyps5/issues/1#issuecomment-7208695309), exact body and author verified by a public GET, same receipt on a second invocation, one remote comment and one ledger dispatch. **Simulated:** the [publisher tests](../../tests/test_pilot_github.py) also cover stale revisions, consent withdrawal, ambiguous sends, rate limiting and read-only reconciliation after restore. | One text report on an opted-in public fork. No live ambiguous POST, remote consent-withdrawal rehearsal or patch publication. API preflight and POST are not atomic; stopping cannot recall a granted send. |
| Install, connect, apply client policies and remove | **Local observed:** wheel installed offline in a clean Python 3.12.9 environment; OpenCode v2.0.21 `/mcps` showed a connected server and an empty list after removing its config; in a full OpenCode agent turn driven by a scripted loopback OpenAI-compatible model, OpenCode called the real `nexus_discover` and `nexus_claim` tools (one `claimed` audit event), omitted `nexus_submit` from the model's tool list under a project `deny` rule, and refused the forced call with `No tool named "nexus_submit"` (no `submitted` event; removing the rule makes the test fail). The same turn passes with OpenCode's `remote` config against the loopback Streamable HTTP bridge, which forwards each caller's bearer token; an SDK client test shows that bridge rejecting a foreign `Host` (421) or `Origin` (403), refusing a missing or revoked token, and recording one claim; Codex CLI 0.172.0 performed real `discover`/`claim` calls via app-server, excluded and refused `submit`, refused discovery after revocation and listed no server after config removal. [Host tests](../../tests/test_pilot_hosts.py); [setup and prompt](participants.md). | The OpenCode turn uses a scripted model, not a real LLM: it proves host wiring and policy enforcement, not that a model chooses the right tools or writes a useful report. Codex was exercised without any model turn. Manual drafting is documented, not an integration. The HTTP bridge is loopback, unencrypted and without OAuth, so it is not a hosted or internet-facing MCP deployment. ChatGPT, a public HTTPS MCP endpoint and unassisted onboarding are **not run**; A2A is not implemented. **Simulated public copy-paste path** ([clean-install](rehearsals/clean-install.md)): an operator agent typed the answers in three Antigravity runs and two OpenCode sessions. With the deployed setup-once prompt, Antigravity asked every setup question in one message, then verified the manifest and prepared a local `NX-0006` patch without any further question (runs `3cf0a4bd` and `25350077`). **Live, operator-assisted full cycle** ([record](rehearsals/clean-install.md#full-public-cycle-with-a-participant-account-live-operator-assisted-2026-11-28)): the same prompt in Antigravity, acting as the non-admin participant `meliodasd`, did the following:
- claimed `NX-0006`;
- opened [PR #11](https://github.com/ForgeMesh-io/nexus/pull/11) from a fork and submitted it;
- FRGMesh validated it independently against the acceptance criteria and voted;
- the maintainer merged at the submitted head (`ef4af63`) without an admin bypass;
- the journal recorded `MERGED` with `audit: []`.

One "Continue." was needed after the claim, and the fork's CI needed maintainer approval. The operator typed the participant's replies. |
| Preserve human work, detach without workflow migration | **Local observed:** existing policy configuration still checks; the GitHub-native contribution workflow, registry root and license are unchanged. Read-only inventory and backups covered nine public Git mirrors, 62 recorded remote refs and paginated issues, PRs, comments and releases. All nine mirrors passed `git fsck --full --no-dangling`; each recorded ref and all export checksums matched. The mirrors also retained 17 pull refs not listed in the inventory. The public Nexus registry's root matched its published SHA-256, and a fresh-cache verification returned the development alpha manifest. | The mirrors and checksums are not a complete GitHub restoration. They do not cover all local refs, uncommitted work or untracked files. Nothing was deleted. No production TUF ceremony or rollout was validated. |
| Positive net value at the same budget | **Offline setup observed; comparison not run.** The [frozen tasks and protocol](rehearsals/three-arm.md) produced six identical-within-pool menus, verified both pinned source hashes, and exercised two fresh Nexus ledgers that refused publication authorization even after a synthetic pass. In the [offline harness check](rehearsals/three-arm.md#offline-harness-qualification), OpenCode `steps` did not enforce request, tool or token ceilings and continued after a response omitted usage. The common dispatcher enforced budgets and source scope in scripted checks. Ministral completed a two-line solo task with five matching receipts. Two concurrent one-turn generations after scripted reads also produced correctly sourced reports with matching receipts, and a 3,328-token prompt was refused before generation. Interruption probes preserved known usage while discarding late output and marked missing usage unknown. | **Runner qualified on metering and control** ([fictional block](rehearsals/three-arm.md#runner-qualification-on-a-fictional-block-2026-11-29)): four complete three-arm blocks on a local GPU engine (Ministral 3B, Qwen3 8B) passed 30/30 fixed checks each, with every receipt matched to the engine log, `unknown: 0`, limits held, no concurrent duplicate Nexus start and a whole-block handoff. Reports were shallow and were not scored. A [second round](rehearsals/three-arm.md#second-round-context-fit-sampling-and-a-model-reviewer-2026-11-29) measured the context fit of the frozen sources (a 12,288-token slot is needed), added per-worker seeded sampling, and built a sandboxed blind `model-reviewed` path. That reviewer **failed calibration** (4/6 with both candidate models, including a pass for a bare restatement), so no scored run was started. [ADR 005](adr-005-comparison-evidence.md) settles the review: the blind sheet is evidence for this comparison only, bound to the archived digests. A consenting human reviewer is preferred; otherwise a labelled `model-reviewed` result supports quality claims only, with reviewer minutes `unknown`. The concurrent probe took 543 s and did not verify multi-step progress within 900 s or OS-level isolation between harnesses. |

**Separate autonomous dual-worker rehearsal (synthetic, not scored):** two local Ministral workers used different fictional excerpts and network namespaces under the same 900 s deadline. Post-run reconciliation matched **10/10** client receipts to engine logs, with no unknown usage or unmatched generation. One worker completed a supported report and stopped after **373.33 s**, using **3,234 tokens** in four requests. The other used **4,715 tokens** in six requests and reached its request cap after **525.49 s** with no report: it repeatedly used the task title instead of the ID and could not read before reservation. The audit exited 1 because both workers did not finish the workflow. Retain the zero-output result; matching usage does not qualify this setup for the scored comparison. No inference was rerun for this reconciliation.

## Reproduce the local checks

**Clean installation and withdrawal (local observed):** [rehearsal and volunteer checklist](rehearsals/clean-install.md). The tested wheel installed in a new environment with a clean home and empty dependency cache using the public index. With only loopback available afterwards, OpenCode `/mcps` showed the connector; a separate SDK call discovered the fixture and was refused after revocation. Removing the project entry made the OpenCode list empty. Uninstall removed all three Nexus entry points and left the ledger intact (`PRAGMA integrity_check`: `ok`). No live model, human usability or GitHub publication was tested in this rehearsal.

**Offline candidate and restore (2026-11-27, local observed):** a separate [verified wheelhouse](rehearsals/clean-install.md#offline-wheelhouse-2026-11-27) installed without network or cache and passed 240 tests. In the zero-publication practice ledger, a scripted MCP client submitted a report; a fresh offline restore preserved the exact audit, revoked access and persisted stop. No live pilot state was touched.

**Installed-wheel CI check:** the [workflow](../../.github/workflows/ci.yml) builds a wheel, installs it with `[mcp]` into a fresh virtual environment outside the checkout, checks import paths, and runs the stdio and Streamable HTTP tests. Missing MCP, an empty selection, or a skipped or expected-failing test fails the step. The separately marked Bubblewrap variants remain opt-in; this check is not a hosted-client or model run.

**2026-11-28 readiness recheck:** the [public surface audit and local rebuild](research.md#release-readiness-audit-2026-11-28) confirm the development portal and reproduce the recorded `f84084a` wheel hash. Release remains on hold; see the recorded limits and next gates.

**Synthetic storage load:** the [SQLite contention and verified restore rehearsal](research.md#sqlite-contention-and-verified-restore-2026-11-28) measures the installed ledger directly at fixed workload and zero publication quota. It is evidence for the pilot's single-host storage decision, separate from usability, hosted-client integration and the blinded comparison.

**Synthetic writer crash:** the [offline `SIGKILL` rehearsal](research.md#sqlite-writer-crash-recovery) left a hot rollback journal and changed main-file bytes before commit. A local read-write open recovered the exact committed database and audit, with the earlier stop and revocation still enforced and zero publications. A read-only CLI audit failed closed before recovery; see the [operator procedure](operators.md#stop-back-up-recover-remove).

**Synthetic blind review, unscored:** the [rubric and effort rehearsal](rehearsals/three-arm.md#synthetic-rubric-and-effort-rehearsal-unscored) filled four opaque rows under a sandbox, rejected a packet with an arm map, and joined separate fictional effort records after capturing the decision sheet. No human timing, real attribution test, official score or thaw of the task pools.

Use Linux, Python 3.12+, the optional MCP extra, and an environment with pytest. To reproduce all acceptance cases, also have `ip`, `unshare`, `bwrap`, `sqlite3`, `curl`, OpenCode and Codex. The `uv --offline` steps require the build environment and wheels already in the local cache. Use a disposable Linux VM instead if unprivileged user namespaces are disabled. Run with synthetic inputs; no GitHub or model credentials are used.

```sh
# From the pilot checkout; use a new parent directory and a Python environment with setuptools >=77.
repo=$PWD
scratch=$(mktemp -d)
uv build --wheel --offline --no-build-isolation --python "$BUILD_PYTHON" --out-dir "$scratch"
uv venv --offline --python 3.12 "$scratch/venv"
uv pip install --offline --python "$scratch/venv/bin/python" \
  "$scratch/forgemesh_nexus-0.1.0a1-py3-none-any.whl[mcp]" pytest
sha256sum "$scratch"/*.whl
cd "$scratch"
unshare --user --map-root-user --net bash -eu -c '
  ip link set lo up
  export NEXUS_TEST_HOSTS=1 NEXUS_TEST_BWRAP=1
  ./venv/bin/python -m pytest --import-mode=importlib -q -rs -p no:cacheprovider "$1/tests"
  ./venv/bin/python -I -m forgemesh check-config "$1"
' bash "$repo"
```

Observed from outside the checkout: **200 passed in 35.51 s**, `OK: swarm 'nexus', 8 task(s)`. SHA-256 of the tested `forgemesh_nexus-0.1.0a1-py3-none-any.whl`: `522e52d4a49694faaf4751f7daaa295dfad8d8c416b574df23ac61520bd73151`. This identifies the tested build, not a signed release or promise of byte-identical builds. See the [operator rehearsal](operators.md#rehearse-without-github) for the installed console commands and the [participant guide](participants.md) for the MCP steps.

With the same installed wheel, the expanded suite (including the experimental trial gate and transport) returned **240 passed in 48.15 s** and `OK: swarm 'nexus', 8 task(s)`. The trial files are rehearsal artifacts outside the production wheel.

For the historical check with a read-only mount and no network, use the pre-existing local test image:

```sh
docker run --rm --network none --read-only --tmpfs /tmp \
  -e PYTHONDONTWRITEBYTECODE=1 -v "$PWD:/src:ro" -w /src \
  sha256:d7f01b97472aec496d268246cc1376c4d2032b26288448b6a17c6b6b0409c255 \
  sh -ec 'python --version; python -m pytest -q -rs -p no:cacheprovider; python -m forgemesh check-config .'
```

Baseline `97fbb27bb683ee41f851390aa6bdfc1e4d6fa424`: **98 passed**, configuration OK. Candidate in the image (Python 3.12.16): **130 passed, 7 skipped in 18.50 s**, configuration OK. Skips: missing `mcp` (the whole MCP module counts as one skip), `sqlite3`, `curl`, and four opt-in host tests. The clean-wheel run covered those paths separately. These are local runs, not published attestations.

### OpenCode diagnostic limits

With a fresh home and project containing `mcp.servers.nexus`, `opencode api --standalone GET /api/config` saw the entry but `GET /api/mcp` returned an empty catalog and its connect route returned `MCP server not found: nexus`. The shared-service probe timed out waiting for startup. The standalone TUI is the proven path for connection and removal in this build; the automation initially misread ANSI repaint fragments rather than a failed connection. An earlier provider probe reported `provider.no-route` for a catalog `openai` override and a closed socket for a custom provider pointed at an unused port; a custom `@opencode/ai/providers/openai-compatible` provider pointed at a live loopback stub works. In this build `opencode run --standalone` reached the model without starting MCP. The TUI's `--prompt` also raced stdio initialization: the scripted provider's first tool list omitted `nexus_discover`, and OpenCode refused the call before listing the tool on the next request. For the interactive test, wait for both the terminal prompt and MCP catalog before sending input. Do not generalize these observations beyond v2.0.21.

## Live gate

**Approved target (2026-11-26):** [FRGMesh/anyps5#1](https://github.com/FRGMesh/anyps5/issues/1), on a public fork of `ForgeMesh-io/anyps5`, asks for a plain-text documentation consistency check pinned to `8cfc7e611e0b0a2c22c6294a76c0fe7bbd8d506c`. A separate private ledger was initialized with `active_limit: 1` and `publication_limit: 1`, task `relinker-docs`, and distinct contributor, reviewer, maintainer and publisher owners. The fork's [consent commit](https://github.com/FRGMesh/anyps5/commit/89d8b1e42b29d21f8bec1bdf567edcd0e72a1ebf) permits one issue and two read paths, with no patch permission. GitHub compare reported `ahead`, one commit, only `.github/nexus.json` changed. Unauthenticated `propose` from the tested wheel against a fresh zero-capacity ledger returned #1 with that exact head, no skips and `truncated: false`; the ledger still had zero tasks and only its `initialized` event.

**Initial blocker (resolved on 2026-11-27):** GitHub initially reported `repository_selection: all` for the private App. No publisher token was minted while that broader scope was in place.

**Antigravity (Gemini) attempt:** `agentapi` needs `ANTIGRAVITY_LS_ADDRESS` and `ANTIGRAVITY_CSRF_TOKEN`; it failed without them. Using the running hub's address and token file, a new conversation (Antigravity 2.35.2) answered `NO_NEXUS_TOOLS`. Its metadata showed `launchedMcpServers: []` although `~/.gemini/config/mcp_config.json` now declares a stdio `nexus` server. The same server entry listed four tools and returned `relinker-docs` through an MCP SDK client. Likely cause, not verified: the app was already running when the file was written. Next check: restart Antigravity by hand and confirm the server under **MCP Servers** before rerunning the turn. After the app restarted, a second probe listed `discover` and `claim` under `nexus` (the conversation metadata still shows `launchedMcpServers: []`, so that field is not a reliable signal).

**Separate [retrospective metering check](rehearsals/antigravity-metering.md):** 14 report and 16 patch generation records contain matching local usage across three views of each response. Complete attempt accounting, pre-dispatch budget limits and provider stop at the deadline were not demonstrated. Neither run qualifies Antigravity for the matched-budget comparison.

**Real agent contribution (observed, 2026-11-26):** an Antigravity 2.35.2 agent running `gemini-4-hydrogen-tiered-high` ("Gemini 4 Hydrogen (High)", read from the conversation's generation metadata) received the [participant prompt](participants.md), driven through `agentapi`. It then:

1. Called the real `nexus.discover` tool, which returned the `relinker-docs` task.
2. Showed the issue, the pinned commit and the task, and asked permission before reserving. Once authorized, it called `claim` (`lease: 1`).
3. Read only the two authorized raw files at the pinned revision. Its first `curl` failed in Antigravity's network sandbox, so it re-ran the command under the host's auto-approval policy.
4. Showed a 1,483-character report and waited for approval before calling `submit` (digest `c6d54c82…43a9`).

The audit gained exactly `claimed` and `submitted`, both by actor `gemini`.

An independent reviewer (a different owner, OpenCode/Claude) fetched both files at the pinned commit and matched all 8 quoted strings verbatim. It recorded `pass` with these caveats: the `--parallel` difference is cosmetic under Ninja, and the report missed the Python 3.9/3.11 minimums. The ledger answered `validated`. The maintainer preview shows author `gemini`, reviewer `claude` and verdict `pass`.

**Real agent patch (observed, 2026-11-26, rehearsal ledger):**

- **Setup:**
  - A fresh ledger (mode `0700`) with one `patch` task `build-doc`: issue 1, base `8cfc7e6`, paths `["docs/dev/BUILD.md"]`, `active_limit 1`.
  - A second MCP entry added to Antigravity's config was not loaded by the running app (`launchedMcpServers: []`; the agent said only `nexus` was available). The entry was removed, restoring the previous config.
  - Instead, the rehearsal ledger received the live `gemini` credential hash (audited as `operator_note`), and its participant API temporarily took port 8775. The already-launched `nexus` bridge therefore reached it without any token change. The live API was restarted on the live ledger right afterwards, and `discover` there returned `[]` again.
- **Agent:** Antigravity 2.35.2, conversation `acd13698-…`, model `gemini-4-hydrogen-tiered-high` ("Gemini 4 Hydrogen (High)", read from the conversation store), driven by the [participant prompt](participants.md), which now has the patch instruction. It:
  1. called `discover` and showed the issue, commit, kind and path;
  2. asked before claiming (`lease: 1`), then read only the issue and the two authorized raw files at the pinned commit;
  3. built the diff in a scratch copy, ran `git apply --check` itself, and showed it;
  4. submitted on approval ([diff](rehearsals/agent_patch.diff), digest `00aa5950…ac42`, 3,268 bytes).
- **Check:** `check-patch` against a depth-1 clone gave `{"ok": true, "files": ["docs/dev/BUILD.md"]}` in 0.91 s.
- **Independent review:** an OpenCode/Claude reviewer, a different owner, applied the diff at the base and recorded **`reject`**. The patch renames the relinker-only directory `build-relinker` to `build`, which the full build at line 98 also uses, despite line 19: "Use a separate build directory for the full build". It also leaves line 239 on `build-relinker`. `authorize` then returned `not_validated`.
- **Audit:** `claimed` and `submitted` by `gemini`, `checked ok`, `reviewed reject` by `claude`.
- **What this shows:** the sandbox check catches form and scope, not meaning, and the independent review caught a well-formed but harmful change. **What it does not show:** a non-technical participant (the operator typed the approvals), or a published patch.

**Codex against the live ledger (observed, 2026-11-26):** the user's real `~/.codex/config.toml` (Codex CLI 0.172.0) was backed up. A `nexus` entry was then appended, with `enabled_tools = ['discover']`, a separately enrolled contributor `codex` (owner `codex-gpt`), and the token read from a 0600 file by `/bin/sh -c`. Through `codex app-server` the following was observed:

1. `mcpServerStatus/list` listed only `discover`.
2. `discover` returned `{"repository": "frgmesh/anyps5", "tasks": []}`. The only task was already submitted by `gemini`, so a second contributor is not offered duplicate work.
3. A forced `submit` call was refused by Codex itself: `tool 'submit' is disabled for MCP server 'nexus'`.
4. After the maintainer ran `revoke`, `discover` returned `unauthorized`.
5. Restoring the backup made the config byte-identical to the original (`cmp`), and `codex mcp list` no longer showed `nexus`.

The audit gained only `enrolled` (codex) and `revoked` (mathis). A real Codex model turn could not run because the local ChatGPT login has expired (`refresh token has expired`); Codex therefore still has **no observed model-driven call**.

The "participant" answers in the Antigravity chat were typed by the operator agent, so this run does not measure a non-technical person's experience.

### Live publication (2026-11-27)

1. The App and repository installation endpoints both returned `selected` for `FRGMesh`, with Issues write, Contents read and Metadata read. A metadata-only token without a repository filter listed exactly one repository, `FRGMesh/anyps5` (`1473459866`); revocation returned HTTP 204. The subsequent publisher token explicitly restricted the repository and permissions and was checked against the installation repository list before use.
2. Issue #1 was open, unlocked, unassigned and had no comments or timeline activity. The default-branch head was still the approved consent commit. Comparing it with the report's pinned base showed one commit changing only `.github/nexus.json`. The report's full digest matched both the stored text and independent `pass` verdict. The publication quota was one, there were no prior grants, and the pre-publication SQLite snapshot passed `integrity_check`. Authorization with a different digest returned `stale_digest` before the exact report was authorized.
3. The installed `publish-github` returned [`7208695309`](https://github.com/FRGMesh/anyps5/issues/1#issuecomment-7208695309). An unauthenticated `GET /repos/FRGMesh/anyps5/issues/comments/7208695309` confirmed the issue, the report's exact body and marker, and `forgemesh-nexus-pilot-frgmesh[bot]` (numeric ID `361657239`). A second invocation returned the same receipt and an independent listing still contained exactly one comment. The ledger recorded one `authorized`, one `dispatch_started` and one `published` event.
4. Publisher token revocation returned HTTP 204. The persisted stop refused discovery; revoking contributor and publisher credentials then returned `unauthorized` at the ledger boundary. The dedicated loopback process exited on SIGTERM and only its Antigravity MCP entry was removed, with the prior config backed up. No application restart, App uninstall or upstream comment deletion was performed. The stopped ledger still passes `integrity_check`. Focused installed-wheel publisher and CLI checks: **43 passed**.

This was a single live delivery of an approved text report, not a volunteer usability test or an experiment under matched budgets. No model request or frozen comparison input was needed for delivery.

### Maintainer feedback (2026-11-28: unknown)

| Pilot artifact | Usefulness and corrections, as reported by the maintainer | Active human review time |
| --- | --- | --- |
| [Published `relinker-docs` report](https://github.com/FRGMesh/anyps5/issues/1#issuecomment-7208695309) | Unknown (maintainer did not report) | Unknown |
| [Rejected `build-doc` patch](rehearsals/agent_patch.diff) | Unknown (maintainer did not report) | Unknown |

The recorded review verdicts and publication receipt establish the pilot outcomes. Maintainer feedback must identify what was used or discarded and any corrections made or still needed. Record recalled time as an estimate and distinguish active review from time spent correcting the work. Do not infer either duration from timestamps, model logs or sandbox check time; use `Unknown` when unavailable.
