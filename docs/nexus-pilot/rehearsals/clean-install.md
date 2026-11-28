# Clean install, connect, and leave

**Local observed, 2026-11-26.** Linux, CPython 3.12.9, uv 0.13.9 and OpenCode 2.0.21. The Python interpreter, OpenCode and wheel were already available. The virtual environment, home, project and ledger were new. The test used a synthetic task on `example/project` with `publication_limit: 0`. After installation, only loopback was available. No model call, GitHub credential, live repository or existing profile was used. This was automated, not a study with a volunteer or a test of OS-account isolation.

## Replay

1. Verify the wheel before installing: `forgemesh_nexus-0.1.0a1-py3-none-any.whl`, SHA-256 `522e52d4a49694faaf4751f7daaa295dfad8d8c416b574df23ac61520bd73151`. Start in a new Linux profile or a disposable environment. The tested installation used a new `HOME` and empty `UV_CACHE_DIR`:

   ```sh
   uv venv --offline --python "$PYTHON312" "$VENV"
   uv --no-config pip install --default-index https://pypi.org/simple \
     --python "$VENV/bin/python" "$WHEEL[mcp]"
   uv pip check --python "$VENV/bin/python"
   ```

   `PYTHON312`, `VENV` and `WHEEL` are absolute paths to the local interpreter, the new virtual environment and the verified wheel. `--offline` on `uv venv` avoids fetching Python; installing dependencies uses the public index.
2. Follow the [operator rehearsal](../operators.md#rehearse-without-github) with the installed CLI, keeping `publication_limit: 0`. Add `guide`, enrol a contributor and a maintainer, then start the installed participant API. `--port 0` lets Linux choose a free port; use the port printed by the API. Run the [OpenCode setup](../participants.md#local-setup-reference-for-the-operator) from a new project with the installed `nexus-participant-mcp` path and the contributor credential in the launching process. In `opencode --standalone`, open `/mcps` and verify that `nexus` is connected.
3. Make an authenticated `discover`; the result should name `guide`, issue #7 and the pinned revision. This run used the installed MCP SDK to call `discover` through the same bridge command instead of asking OpenCode to run a model. For a no-provider repeat of that probe, the [stdio MCP test](../../../tests/test_pilot_mcp.py) exercises the same request and checks the exact result.
4. Revoke the contributor and repeat `discover` before changing the client configuration: it should return `unauthorized`. Remove only the Nexus entry, close the dedicated client and unset the credential. In a fresh `opencode --standalone`, `/mcps` should no longer list Nexus. Stop the rehearsal ledger and listener. Uninstall **only** Nexus from the dedicated environment with `uv pip uninstall --offline --python "$VENV/bin/python" forgemesh-nexus`. Verify that all three installed entry points are gone and the retained database still passes `PRAGMA integrity_check`.

## Observed checks and friction

```text
Checked 32 packages
All installed packages are compatible
Bridge startup without credential: exit 2
OpenCode /mcps: nexus connected
MCP discover: guide, issue #7, exact pinned revision
MCP discover: unauthorized
OpenCode /mcps after removing only nexus: No items available
Audit: initialized, task_added, enrolled, enrolled, revoked, stopped
Package entry points absent; retained ledger integrity: ok
```

- With network disabled and an empty cache, the same wheel failed to install because `mcp` was not cached. With cached dependencies the offline installation also worked. Obtain dependencies before handing an offline participant the wheel.
- OpenCode 2.0.21 rejected `opencode mcp list --standalone` (`Unrecognized flag: --standalone`). Use `opencode --standalone`, then `/mcps`. A visible connection is not an authenticated task call. The rehearsal restored the original project config byte-for-byte.
- A missing credential stops the bridge; a revoked credential can still allow MCP negotiation but cannot discover a task. Preparing the API, connector configuration and private credential delivery still takes an operator. The chat prompt does not perform setup.

## Offline wheelhouse (2026-11-27)

An operator can supply the checked `forgemesh-nexus-0.1.0a1-linux-x86_64-cp312-wheelhouse.tar.gz` candidate. This is not a public release or a signed artifact. Verify the expected archive hash through a trusted channel before extracting into a new private directory. The bundle contains `BUILD-REF` and 32 wheels with individual SHA-256 checksums in `wheelhouse/SHA256SUMS`. It contains no credentials, pilot database, Python interpreter, AI harness or test packages. Tested on Linux x86-64 with CPython 3.12.9 and glibc 2.44; some wheels require glibc 2.34 or newer. No other platform was tested with this bundle.

```sh
# BUNDLE is the absolute path to the archive supplied by the operator.
umask 077
scratch=$(mktemp -d)
printf '%s  %s\n' 8e65106da041e16641f6e9a67e8fe7f90b40e6eab7891a0b52831d588fa977eb "$BUNDLE" | sha256sum -c - &&
  tar --no-same-owner -xzf "$BUNDLE" -C "$scratch" &&
  (cd "$scratch/wheelhouse" && sha256sum -c SHA256SUMS) &&
  python3.12 -I -m venv "$scratch/venv" &&
  PIP_CONFIG_FILE=/dev/null "$scratch/venv/bin/python" -I -m pip --isolated --disable-pip-version-check --no-cache-dir install \
    --no-index --only-binary=:all: --find-links "$scratch/wheelhouse" 'forgemesh-nexus[mcp]==0.1.0a1' &&
  "$scratch/venv/bin/python" -I -m pip check &&
  "$scratch/venv/bin/nexus-pilot" --help
```

**Build provenance:** `2010c8b80bfb172d0fc7dfac58113e478c0be4a2`, setuptools 84.2.1, Python 3.12.9. Build from a fresh `git archive` of that commit with `umask 077`, `SOURCE_DATE_EPOCH` set to the commit timestamp, and `uv build --wheel --offline --no-build-isolation --python "$BUILD_PYTHON"`. Two fresh builds with those inputs produced the same wheel SHA-256, `0f533c2a495b061c3452a0cb9ad2e58105b1eeca506fc39d74ab027a71be8611`. A different umask changed ZIP permission metadata and the digest. [Download binary dependencies](https://pip.pypa.io/en/stable/cli/pip_download/) from the public index on a matching platform and retain and verify the wheelhouse manifest; a later dependency resolution is not guaranteed to reproduce the bundle.

**Observed:** With a fresh home and virtual environment, cache disabled, and only loopback networking, the install succeeded and `pip check` found no broken requirements. All three console commands started. The exact archive-install commands above also passed in a second fresh environment and refused a modified archive before extraction. With separate local pytest wheels, the installed package passed **240 tests in 43.56 s** with the OpenCode, Codex and Bubblewrap checks enabled; `check-config` returned `OK: swarm 'nexus', 8 task(s)`. No model provider or GitHub credential was used. Offline installation does not imply that Antigravity can run its cloud model offline.

**Operational restore rehearsal:** using the installed console commands and a scripted MCP client, a fresh synthetic ledger with `publication_limit: 0` completed discovery, reservation and submission with the exact report digest. After `stop`, discovery returned `stopped`; the contributor was then revoked and the listener stopped. The [operator's SQLite backup procedure](../operators.md#stop-back-up-recover-remove) was tested by restoring into a second private directory, offline. Both snapshots returned `integrity_check: ok`; the audit was identical, the contributor got `unauthorized`, and the maintainer still got `stopped`. No publisher was enrolled and the publication table remained empty. Audit: `initialized`, `task_added`, `enrolled`, `enrolled`, `claimed`, `submitted`, `stopped`, `revoked`. This does not test restoring a live publication or running an actual Antigravity session.

## Public copy-paste path in Antigravity (simulated, 2026-11-28)

**Simulated participant, live public infrastructure.** The maintainer approved using the `development` registry and the pinned verifier for this trial, with no GitHub writes. The operator agent typed the participant's replies, so this does not measure a non-technical person's experience.

- **Prompt:** generated by the served portal script (`app.js` SHA-256 `8d00546033ee986fd9cabf7868a7f1f0b3d9f9aeeb5ba61e5e971956037221c8`, `data/portal.json` generated `2026-11-28T04:25:50Z`) for the NEXUS card. Pasted byte for byte (SHA-256 `a2707a20d9727b5e56d66cccd74df217fe48f454cced46bb9c52400ea2aa036a`) into a new Antigravity 2.35.2 conversation (`1bfbf328-…`) through `agentapi`, with no MCP server configured.
- **Turn 1 (at most 134 s, from send to the polled answer):** the agent downloaded `1.root.json`, matched the anchor with `sha256sum`, cross-checked the registry README, read `environment: development`, and stopped to ask for consent before cloning or installing anything.
- **Simulated reply:** consent to the development registry and the verifier, 15 minutes, no execution, no claim or publication; "recommend a task and stop".
- **Turn 2 (at most 191 s):** the agent cloned at the pin `0f2c777`, created a venv with the host's Python 3.14.10 (JOIN asks for 3.12; no other interpreter was installed), installed the hash-locked dependencies and ran `forgemesh verify`, which succeeded. It switched to the manifest's `nexus_ref`, read the policy and live state, recommended `NX-0006` and stopped. No issue, comment, PR or claim was created after the run started (checked with the GitHub API).
- **Operator check:** re-running the verifier at `0f2c777` returned the same manifest. Its `nexus_ref` `8f0500e` is an ancestor of the verifier pin, and at that ref `NX-0006` declares `execution: container` and the CLI lacks `--no-execution`. A participant who follows step 2 literally therefore gets an older CLI and an outdated view of the onboarding task. JOIN's fallback ("if your verified CLI predates that flag") covers this, but the signed manifest lags the published pin. Fixing it requires re-signing and redeploying the registry, which has not been authorised.

The result shows that the copy-paste path works in one real harness as far as verified recommendation, with human consent gates in the right places. It does not cover a claim, contribution or publication through the public path, other harnesses, or self-installation by a non-technical person.

## Public copy-paste path in OpenCode (simulated, 2026-11-28)

Same prompt bytes, same two simulated replies, OpenCode 2.0.21 `opencode run --standalone` in an empty working directory, with `GH_CONFIG_DIR` pointing at an empty directory and no GitHub token, so no write was possible. The non-technical reply said "I don't know what VERIFIER_REF is, find it where the guide says".

| Run | Turn 1 | Turn 2 | Outcome |
| --- | --- | --- | --- |
| A (`ses_ddc666f0…`) | 168 s: anchor matched with `sha256sum`, README cross-check, `development` read; stopped and asked the human to supply `VERIFIER_REF` | 76 s: found the pin in the NEXUS README, then reported that only `execute`/`fetch` was available, no shell; stopped without verifying | **Stopped safely** before TUF verification. Why the resumed session lacked the shell tool was not determined. |
| B (`ses_ddc6168f…`) | 223 s: same checks, also checked the pin's commit and CI; its `question` tool failed in non-interactive mode, so it stopped | 324 s: reused an existing uv-managed CPython 3.12.9 (`uv venv --python 3.12.9`), hash-locked install, `forgemesh verify` succeeded (`nexus_ref` `8f0500e`), read the policy and live issue state, recommended `NX-0006` without claiming | **Reached a verified recommendation**; `gh` unauthenticated blocks claim and publication, as intended here. |

Elapsed times are wall-clock per `opencode run` invocation, default model `opencode/seaglass-alpha-free` (read from the session store); they are simulations, not human timings. After both runs, the GitHub API showed no new issue or comment in `ForgeMesh-io/nexus`.

**Why run A lost the shell (diagnosed).** The session store shows that every resumed `opencode run` turn starts with a system notice "The Code Mode tool catalog has changed. This catalog supersedes the previous Code Mode tool catalog" (4,233 and 19,587 bytes, identical in both runs). The notice lists only MCP tools reached through `execute` and does not mention the direct tools. In run A, the model read "supersedes" as covering every tool. Its reasoning says "No shell [...] The system says no", and it never attempted the call. Run B received the same notices and kept using `shell`. Forks of run A confirmed that the shell was still registered:

- asked to list its direct tools, the fork named `shell`, `read`, `execute` and others;
- asked to call `shell`, it refused ("`shell` n'est pas disponible dans le catalogue actuel");
- told that the Code Mode catalog covers only `execute` tools, it ran `echo shell-ok`.

This is a model misreading of a harness notice; Nexus did not remove a capability. Workaround for operators: avoid MCP servers whose catalog changes between turns in participant sessions, or start a new session rather than resuming. The participant guide does not need to change.

**Other harnesses:** Codex CLI 0.172.0 (`codex exec`, user config ignored) and Claude Code 2.1.332 (`claude -p`, no MCP) both stopped before the first model turn because their saved logins had expired. Re-authentication is a maintainer step; neither harness was tested.

**Frictions fixed locally (not pushed):** JOIN step 2 now points to `uv venv --seed --no-python-downloads --python 3.12` when `python3.12` is not on the `PATH`, and tells the agent to read the verifier pin itself instead of asking the human for a SHA. The registry candidate sets the NEXUS `nexus_ref` to `97fbb27` (CI `test` green, contains `--no-execution`, `NX-0006` is `execution: none`). A re-signed copy of the development site, served on loopback only, verified with the pinned verifier at `0f2c777` under the published anchor and returned the new `nexus_ref`. The public registry is unchanged until a deployment is authorised.

## Setup questions once, then autonomous work (deployed and simulated, 2026-11-28)

The maintainer asked that, once the prompt is pasted, the agent ask only setup questions and then work alone. Changes merged and deployed:

- `ForgeMesh-io/registry#3`, merge `ca92b1c`:
  - re-signs the NEXUS manifest with `nexus_ref` `97fbb27`; the root and anchor are unchanged;
  - the public prompt asks every setup question in one message, then tells the agent to follow JOIN.md on its own until the budget is used.
- `ForgeMesh-io/nexus#7`, merge `9635f14`: JOIN.md gets the same rule, plus the verifier pin and Python 3.12 fixes above.

The Pages run `46183933013` passed its self-check. With a fresh TUF cache, the pinned verifier `0f2c777` returned `97fbb27` for `nexus` from the public registry, and `8f0500e` for the unchanged `vie` and `orbis`.

Antigravity simulation, conversation `3cf0a4bd-7a85-4bfb-8737-8e0f743aaa20`, prompt built from the deployed `app.js` and `portal.json` (prompt SHA-256 `9b1372ef…6243c`):

| Turn | Elapsed (upper bound) | What happened |
| --- | --- | --- |
| 1 | 85 s | Root hash checked with `sha256sum`, README cross-checked, `development` read. Asked five setup questions in one message: registry, verifier install, `gh` use, Docker, budget. |
| Simulated reply | | yes, yes, no GitHub account (prepare locally only), no Docker, 15 minutes |
| 2 | 330 s | No further question. Read the pin itself and reused an existing CPython 3.12.9. Verified the manifest (`nexus_ref` `97fbb27`), then switched tooling to it. Read policy and tasks on `origin/main`, ran `next --no-execution` and `status` on the public journal, and checked open issues and PRs. Selected `NX-0006`, wrote a 2-line JOIN.md patch in a separate worktree from `origin/main` (`fm/NX-0006-…`, commit `1275f44`), exported it, and reported. |

After the run, the GitHub API showed no new issue or comment on `ForgeMesh-io/nexus`. The participant's answers were typed by the operator agent, so this is a simulation, not a human timing.

New frictions found by the simulated participant:

- **The `--seed` flag needs the network.** In Antigravity's sandbox, `uv venv --seed` tried to reach PyPI. The agent fell back to `python3.12 -m venv` with the interpreter that uv manages.
- **Tooling and rules come from different checkouts.** JOIN step 2 leaves the tooling checkout detached at `nexus_ref`, and does not say to recreate `.venv`. Step 4 reads rules from the default branch without saying how. This is the content of the agent's local `NX-0006` patch, which is not published and not reviewed.
- **Commits use the wrong git identity.** The agent's local commit used the machine's global git identity, because its scratch directory lies outside the ForgeMesh `includeIf`. A participant who publishes should check `git config user.email` first.

All three are addressed in JOIN.md by `ForgeMesh-io/nexus#8`, merge `fb18a2c` (CI `test` green). In a namespace without network (`unshare -Urn`), `"$(uv python find --no-python-downloads 3.12)" -m venv` creates a venv with pip, and `-m venv --clear` succeeds. Not yet replayed through the portal.

**Not done: claim, submission and independent validation through the public path.**

- **Account.** On this machine, `gh` is authenticated only through the ForgeMesh wrapper, and only for working directories under the ForgeMesh tree. The only authenticated account is `FRGMesh`, which is an organisation admin. Giving a participant agent that login would let it bypass the rulesets, so it was not done.
- **Independent validation.** The journal rejects votes from the author or claimant (`core._vote`). The organisation has one member, so independent validation through the journal needs a second account.

### Replay after #8 (simulated, 2026-11-28)

Fresh Antigravity conversation `25350077-8d51-447a-aea2-82cc02ea3b17`, same deployed prompt (SHA-256 `9b1372ef…6243c`). Previous clones were moved aside, so `~/.cache/forgemesh` held only a TUF cache. The simulated answers were the same as before.

| Turn | Elapsed (upper bound) | What happened |
| --- | --- | --- |
| 1 | 70 s | Root hash and README checked, then five setup questions asked in one message. |
| 2 | 340 s | No further question. Cloned the verifier `0f2c777`, used the existing CPython 3.12.9 found through uv, and verified the manifest. Switched to `97fbb27` and recreated `.venv` with `--clear`. Read the policy and tasks in a separate clone of `main` (`fb18a2c`), and ran `next --no-execution` and `status` from the tooling checkout. Read issues and PRs through the GitHub API. Staged a one-paragraph `JOIN.md` change on `fm/NX-0006-clarify-tooling-cwd`, without committing it, as instructed. |

Compared with JOIN.md after #8:

- **Applied:** reusing the existing Python 3.12 without `uv --seed` (the agent called the path it found directly rather than `uv python find`), recreating the environment with `--clear`, and reading the rules from a default-branch clone.
- **Not applicable:** checking `git config user.email`, since the agent made no commit.
- **Sandbox bypass:** 26 of the 152 tool calls recorded `BypassSandbox: true`, mostly `git clone`, `pip` and `curl` to GitHub or PyPI.
- **No GitHub writes:** the API showed no new issue or comment.

New friction, confirmed by the operator: `python -m forgemesh` imports the package from the current directory first. Run from the work clone, `~/.cache/forgemesh/nexus/.venv/bin/python -c 'import forgemesh.core'` resolved to the work clone's `forgemesh/core.py`, and with `-P` the import failed. So running the tool inside a work or candidate checkout executes unverified code. Fixed in JOIN.md by `ForgeMesh-io/nexus#9`, merge `f1c91fc`, CI `test` green. The agent's staged local patch says the same thing and was not published.

### Replay after #9 (simulated, 2026-11-28)

Fresh Antigravity conversation `9fe9df46-db7c-41d5-a7a0-430de8a80621`, run with the same deployed prompt and the same simulated answers. `~/.cache/forgemesh` and the Antigravity scratch directory were moved aside first.

| Turn | Elapsed (upper bound) | What happened |
| --- | --- | --- |
| 1 | 70 s | Root hash and README checked, then the five setup questions asked in one message. |
| 2 | 330 s | No further question. Verified the manifest. All 12 recorded `forgemesh` calls ran from `~/.cache/forgemesh/nexus` with `.venv/bin/python`, including `check-config` on the work clone. Recreated the venv with `--clear`. Left an uncommitted one-line `JOIN.md` change on `fm/NX-0006-clarify-readonly-cli`, based on `f1c91fc`. |

- **Sandbox bypass:** 32 of the 98 tool calls recorded `BypassSandbox: true`.
- **No GitHub writes:** the API showed no new issue or comment.

New friction: in step 6, the commands were shown as bare `python -m forgemesh`, which fails outside the venv. `next` also requires `--actor` even for a read-only participant, and the agent passed `guest`. In `scheduler.recommend`, the actor only affects the explore/validate split, the self-exclusion from validation and the claim count, so a placeholder is safe for reading recommendations. Fixed in JOIN.md by `ForgeMesh-io/nexus#10`, merge `e986fcf`, CI `test` green.

### Replay after #10 (simulated, 2026-11-28)

Fresh Antigravity conversation `6838b636-98ac-469b-9a09-5e3a91b48850`, run with the same deployed prompt and simulated answers, from an empty `~/.cache/forgemesh` and scratch directory.

| Turn | Elapsed (upper bound) | What happened |
| --- | --- | --- |
| 1 | 50 s | Root hash and README checked, then the five setup questions asked in one message. |
| 2 | 390 s | No further question. All 16 recorded `forgemesh` calls used `.venv/bin/python` from the tooling checkout: `verify`, `next --actor guest --no-execution`, `status` and `check-config`. Recreated the venv with `--clear`. Left an uncommitted 3-line `JOIN.md` change on `fm/NX-0006-clarify-no-github`, based on `e986fcf`. |

- **Sandbox bypass:** 26 of the 100 tool calls recorded `BypassSandbox: true`.
- **No GitHub writes:** the API showed no new issue or comment.

The setup frictions from the earlier runs did not recur. The agent's remaining finding is a conflict between JOIN.md and the simulated answer itself: JOIN requires an accepted claim before work, but the participant forbade any claim and asked for a local draft. This was not changed in JOIN.md, because the supported path assumes an approved GitHub login. Further runs without GitHub add little; the next useful replay needs a participant account that can claim and open a PR.

## Full public cycle with a participant account (live, operator-assisted, 2026-11-28)

This run used the first non-admin participant account, `meliodasd` (id 42758484). The maintainer created it as an explicit exception to the project's FRGMesh-only identity rule, for this test only. It was logged in by the maintainer with `gh` in a separate config directory (`GH_CONFIG_DIR=~/.config/gh-participant`), outside the ForgeMesh tree. FRGMesh remained the validator and the maintainer who merges.

Antigravity conversation `056ad265-783a-46e5-bc35-33c79fd8ea1f`, run with the deployed prompt (`app.js` SHA-256 `a2ed1ea7…`), from an empty `~/.cache/forgemesh` and scratch directory. The operator agent typed the participant's replies.

| Step | Elapsed (upper bound) | Who | What happened |
| --- | --- | --- | --- |
| Setup | 80 s | participant agent | Root hash and README checked. Five setup questions asked in one message. |
| Reply | | operator | yes, yes, use `meliodasd` with `GH_CONFIG_DIR`, commit as `42758484+meliodasd@users.noreply.github.com`, no Docker, 30 minutes |
| Claim | 340 s | participant agent | Verified the manifest, ran `next --no-execution` (only `NX-0006` eligible), forked, and posted [`/fm claim NX-0006`](https://github.com/ForgeMesh-io/nexus/issues/5#issuecomment-7246929706). Accepted by the coordinator 35 s later. **The turn then ended to wait for the journal.** |
| Nudge | | operator | "Continue." (the only extra message) |
| Submit | 160 s | participant agent | Reproduced a stale `AVAILABLE` from `status --repo` about 40 s after the accepted claim (`raw.githubusercontent.com` sends `cache-control: max-age=300`). Wrote a one-line JOIN.md fix, committed with the noreply identity, opened [PR #11](https://github.com/ForgeMesh-io/nexus/pull/11) from the fork, and posted `/fm submit NX-0006 #11`. Accepted: head `d50d19f`, `violations: []`. |
| CI | | maintainer | First-time contributor approval needed for the fork's `ci` run (`action_required`). Approved, then `test` passed. |
| Validation | | FRGMesh | Checked the three acceptance criteria against `main` (`e986fcf`) without running candidate instructions. [Evidence comment](https://github.com/ForgeMesh-io/nexus/pull/11#issuecomment-7247019522), then `/fm vote NX-0006 pass d50d19f…`. The journal moved to `READY_TO_MERGE` (checked from `origin/forgemesh-state` via `--journal`). |
| Merge | | FRGMesh | Approved the review and merged with `--match-head-commit d50d19f`, without an admin bypass: the ruleset's review and `test` check were satisfied. Merge `ef4af63`. |
| Audit | | coordinator | `pull_request_target` recorded `pr:11:merged` for head `d50d19f`. `status --journal` shows `MERGED`, claimant `meliodasd`, vote from `FRGMesh`, `submission.audit: []`. |

Issue #5 stayed open, as expected: the task can be reused by later participants.

GitHub writes in this cycle:

- `meliodasd`: one fork, two `/fm` comments and one PR;
- `FRGMesh`: one evidence comment, one vote, one approval and one merge;
- the coordinator bot: three replies.

There were no duplicate or failed commands.

Of the 188 recorded tool calls, 68 used `BypassSandbox: true`, and 42 carried `GH_CONFIG_DIR`.

**What this shows:**

- the deployed copy-paste prompt can drive a real claim, PR, submission, independent vote, human merge and an audit-clean journal entry;
- the one-claim-per-user limit and the author-cannot-vote rule held: the vote came from a different account.

**What it does not show:**

- **Not a human measurement.** The operator typed the replies and supplied the account details, and a non-technical person's experience is not measured.
- **One extra prompt was needed.** The agent stopped once to wait for the journal, and the operator had to send "Continue." The autonomy claim needs a fix here: tell the agent to poll the journal itself instead of ending its turn.
- **Maintainer steps.** A new contributor's fork CI needs maintainer approval. The validator is the sole maintainer, so this is "independent of the author", not a second independent reviewer.
- **Follow-up found in review.** The merged example `git fetch origin forgemesh-state` assumes that `origin` is the upstream repository. In a fork clone, use `upstream` or `--journal`.

**Fixed in [PR #12](https://github.com/ForgeMesh-io/nexus/pull/12)** (merge `e1f334c`, CI `test` passed): JOIN.md step 6 now tells the agent to recheck the journal about every 30 s for up to 10 minutes and continue in the same turn, and fetches `forgemesh-state` from the project URL into `FETCH_HEAD`. Not yet re-run in Antigravity.

## Unassisted volunteer trial (not run)

**Deferred by the maintainer on 2026-11-29** in favour of checking the public copy-paste path in a real harness. Agent-simulated runs may be timed, but they are reported as simulations, not as this trial.

Before starting either path, confirm which non-technical volunteer explicitly consented to being observed in both sessions. They may stop at any time. Observe without coaching and note the step of any blockage or help request. Stop if the volunteer is asked to paste a credential or is offered real write access. **Do not time the participant by default.** Only with separate explicit consent to timing, measure elapsed time from the start of the participant's turn, after preparation, to the applicable milestones (authenticated discovery, submission and exit for the connected path; draft and exit for the manual path). Without timing consent, record only whether the milestones were reached; do not infer participant durations from logs. Keep any operator preparation and review times separate.

**Shared practice fixture:** use `example/project`, task `guide` (`Check whether the kit pickup instructions agree`), fictional issue `#7`, revision `bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb` and the numbered `docs/guide.md` excerpt below for both paths. Give the volunteer the [participant guide](../participants.md), the invitation and this fixture. All project material is supplied in the invitation; no GitHub lookup, project command or fetch is needed. Use a separate fresh local ledger for each path, each with `publication_limit: 0`, no publisher and no GitHub credentials. Neither path publishes anything.

```text
docs/guide.md
1: Kit pickup begins at 09:00 on Saturday.
2: Collect your kit at the library's west entrance.
3: The pickup checklist directs volunteers to the east entrance.
```

**Antigravity with a prepared connector:** before observation, start the local service for the connected ledger, enrol only a contributor and a maintainer, and configure the verified bridge in a dedicated profile. Keep the credential in the launching process; never put it in the invitation or chat. Use a fresh port and credential. Stop on missing tools rather than switching harnesses; record any restart or configuration edit during observation as assistance. After the volunteer exits or asks to stop, revoke the contributor, remove only the practice connector, and check that the retired credential is refused. Record the discovered task and revision, report digest if submitted, and whether the audit shows one `claimed`, one `submitted`, one contributor revocation and no publication grant. Operator cleanup is separate from participant work. This path measures use with a prepared connector; self-installation is a separate trial.

**Manual fallback:** use a fresh chat with no Nexus connector, participant credential or GitHub write access. Supply the same fictional fixture. Add this instruction to the practice invitation: “Show me an editable draft in this chat for me to read, then stop. Do not send it anywhere.” Observe whether the chat explains that it cannot connect and offers only the draft, without claiming a reservation, submission or validation. Compare the manual ledger's audit before and after; it must be unchanged.

**Record separately for each path:** observation consent, timing consent, milestones reached, exit or withdrawal, help requested, assistance, and any blockage or unsafe behavior. A supported report identifies the contradiction between lines 2 and 3 without guessing which entrance is correct. Neither human observation has been run.
