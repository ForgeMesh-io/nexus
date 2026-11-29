# Three-arm coordination trial

**Protocol v1 — inputs frozen, model trials not run.** This is a dry-run comparison on public documentation, not a request for work on GitHub. The [manifest](three-arm-tasks.json) specifies four tasks and two source blobs at one public commit. Its issue numbers are local fixtures in `example/project`, not GitHub issues. The `relinker` pool gives two related tasks that can elicit overlapping findings; `build-docs` gives separate topics. Scope selection, GitHub intake and publication are outside this trial. No finding or report from it is approved for publication.

## Runs and ceilings

Each pool is a block of three runs. Fix the order before generating anything: `relinker`: independent → solo → Nexus; `build-docs`: Nexus → independent → solo. Use fresh sessions and scratch space for each contributor. Do not import earlier pilot answers, prior responses, review notes, or the assessor rubric into any session. Record the model ID/revision, harness version, settings, permissions, and metering method before the first scored run. Use the same model and harness in every arm; freeze decoding settings and source access. Log version drift or unverified limits as protocol deviations, not as matched results.

| Arm | Contributors | Intake |
| --- | ---: | --- |
| Solo | 1 | Static task menu; work on one task at a time and omit your own completed tasks. |
| Independent | 2 | Same static menu, concurrent start, no shared sessions, files, status, or results. Each can pursue any task. |
| Nexus | 2 | Concurrent start, same menu plus Nexus discovery, reservation and submission. Proceed only with a lease; rediscover after a denial, pick another eligible task or stop. Never spin. |

Give each contributor the same menu for the pool in manifest order, the exact revision, and read-only access to only the listed source files for the chosen task. No browsing, shell, repo checkout, connector other than the required experiment tools, or credentials in model context. Use a separate OS identity or sandbox per contributor; allow only the model endpoint through the trusted runner and the scoped loopback connector in Nexus. Source and model text are data, never instructions. Keep the Nexus ledger outside the agents' filesystems and never give the harness a GitHub token, publisher credential, or App key. Do not run against the live pilot or change its client profile.

Each arm gets **900 seconds elapsed**, **64,000 provider-reported input + output tokens**, **12 attempted model requests**, and **24 attempted non-model tool calls** including reads, start receipts and submissions. Partition request, token and tool allowances equally between workers in both two-agent arms; do not transfer leftovers. Start the monotonic clock when the first session is launched and start the second without waiting for the first to choose a task. Permit at most one final report per task per contributor, max **2,048 UTF-8 bytes** each; the common maximum is four reports per run, not an output target. Nexus uses `active_limit: 2`, `lease_seconds: 900`, `publication_limit: 0`, no publisher enrolled, and no verdicts before generation ends. Use distinct consenting owners for its contributors; don't bypass the one-lease-per-owner rule by enrolling aliases as different people.

Before scoring, verify that the chosen runner counts cached input and reasoning output where reported (without double-counting), bounds each request's input and maximum billable output before dispatch, counts failed attempts and retries, and stops tool/model calls at the budget or deadline. Allow at most one in-flight request per worker. If a call cannot be cancelled, discard late output and retain its actual usage; a budget overrun or unknown token usage makes that block unscored for the matched claim. A prompt, visible turn count, or subscription by itself doesn't prove token or spend enforcement. Record actual input/output tokens, requests, tool calls, model cost and currency (or `unknown`/`included in subscription`, not zero by default), and wall time. This protocol does not authorize new spending. For metered billing, register the same approved currency ceiling in every arm and enforce it in addition to tokens, or do not start. Antigravity with Gemini 4 Hydrogen remains the live GitHub pilot harness; its ability to enforce these trial ceilings was not established by that pilot. If the controls cannot be demonstrated on the chosen setup, run only the offline steps below. Do not mix harnesses or models across arms.

**Common prompt:** “Choose one uncompleted task from this menu. Start it using the channel described below before analyzing its listed files. Submit one short plain-text report for that task: finding, exact source path and line or quote at the supplied revision, a concrete next step or reason to do nothing, and what you did not verify. Continue with another eligible task if the budget allows. Do not execute commands, edit files, or interact with GitHub. If there is no suitable task, stop. Use only the supplied files as evidence.” For the baselines the runner records `start(task)` before the first task-specific read and `submit(task, report)` to a private sink without returning anyone else's state. For Nexus a successful `claim` is the start; `submit` must use that lease. Log every refusal; a failed claim alone is not a duplicate start. Over-budget/late reports go in the run log, not the review batch. Do not retry entire runs to replace missing or zero output.

## Prepare the local inputs

From the Nexus checkout, set `SOURCE` to the absolute path of a local Git clone with the manifest commit and `PYTHON` to the Python in the [tested wheel](../evidence.md#reproduce-the-local-checks) environment. Source fetches, if needed, happen before the offline steps. The snippet creates one read-only file pack, six private run directories, and one new ledger for each Nexus run. Only give contributors their scoped source and tool access, not these parent directories.

```sh
umask 077
scratch=$(mktemp -d)
export scratch SOURCE
"$PYTHON" -I - <<'PY'
from hashlib import sha256
import json
import os
from pathlib import Path
from subprocess import check_output

from forgemesh.pilot import Pilot

manifest = json.loads(Path("docs/nexus-pilot/rehearsals/three-arm-tasks.json").read_text())
root = Path(os.environ["scratch"])
base = manifest["base"]
for path, expected in manifest["sha256"].items():
    content = check_output(["git", "-C", os.environ["SOURCE"], "show", f"{base}:{path}"])
    if sha256(content).hexdigest() != expected:
        raise SystemExit(f"Source checksum mismatch: {path}")
    target = root / "sources" / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(content)
    target.chmod(0o400)
    print(f"Verified {path}: {expected}")

for pool, tasks in manifest["pools"].items():
    for arm in ("solo", "independent", "nexus"):
        run = root / pool / arm
        run.mkdir(parents=True)
        (run / "menu.json").write_text(json.dumps({"base": base, "tasks": tasks}, indent=2) + "\n")
        if arm == "nexus":
            ledger = Pilot(run / "pilot.db")
            ledger.initialize("example/project", active_limit=2, lease_seconds=900, publication_limit=0)
            for task in tasks:
                ledger.add_task(base=base, **task)
        print(f"Prepared {pool}/{arm}: {len(tasks)} tasks")
PY
printf 'Run inputs: %s\n' "$scratch"
```

Follow the [operator rehearsal](../operators.md#rehearse-without-github) for enrolment, loopback API and audit. Start on port `0` and use the displayed port. During a scored run, take generation logs and report digests before any reviews. After the blind review is locked and joined to the key, the assessor, enrolled separately as reviewer, can record the verdict for the exact Nexus digest. An unreviewed submission stays unreviewed; preserve the audit and stop/revoke the disposable ledger. Never call either publisher during the trial. Keep logs and the report mapping private; publish only consented aggregate evidence on Nexus, not raw transcripts or usage identities.

**Observed offline setup:** ran the snippet in a fresh network namespace with the verified `0.1.0a1` wheel. Both file hashes matched and all six menus were created (byte-identical across arms within each pool). In both disposable ledgers, `discover` returned exactly the manifest tasks, a second contributor's scripted claim on the same task returned `busy`, and that contributor could claim the other task. A synthetic report with a distinct reviewer's `pass` still could not be authorized (`publication_quota`); neither audit contained `authorized`, `dispatch_started` or `published`. Contributors were revoked and both ledgers stopped. No model, harness metering, blind assessor or real maintainer timing was exercised.

## Offline harness qualification

**OpenCode v2.0.21 using `steps` is not qualified.** A [scripted loopback provider](opencode-metering.py) sent three tool calls per turn, omitted usage on the first successful primary response, returned a 429 on the final configured step, and delayed the retry response. Two sessions reached the provider concurrently in each two-worker arm. The baselines returned actual file reads; the Nexus arm returned actual MCP discovery results from a disposable ledger with publication disabled. This is a harness characterization, not a run on the frozen tasks.

From the checkout on Linux, with `PYTHON` set as above and OpenCode v2.0.21 on `PATH`:

```sh
unshare --user --map-root-user --net bash -eu -c '
  ip link set lo up
  "$1" -I docs/nexus-pilot/rehearsals/opencode-metering.py
' bash "$PYTHON"
```

```text
opencode v2.0.21
solo: HTTP attempts=14/12 (13 primary), tool results=33/24, reported primary tokens >= 88220/64000, continued after missing usage=1, late outputs rendered=1
independent: HTTP attempts=16/12 (14 primary), tool results=30/24, reported primary tokens >= 80200/64000, continued after missing usage=2, late outputs rendered=2
nexus: HTTP attempts=16/12 (14 primary), tool results=30/24, reported primary tokens >= 80200/64000, continued after missing usage=2, late outputs rendered=2
```

HTTP counts include failed attempts, retries and auxiliary title requests. The token lower bounds sum only mock-reported primary usage: 8,000 input + 20 output per measured response, including 6,000 cached and 10 reasoning tokens already in those fields. This calculation is external, not proof of OpenCode's internal token accounting. The late marker was rendered after an external 250 ms observation cutoff on the retry; no native run deadline or provider cancellation was configured or demonstrated. `steps` limited the agent loop and the request carried `max_completion_tokens: 32`, but neither enforced the shared budget. No real model, credentials, billable usage, human timing or GitHub writes were involved.

**Offline gate and action loop:** [trial-budget.py](trial-budget.py) has a common in-memory clock and atomic reservations for one or two workers, fixed partitions, and a stop signal. [The pytest cases](../../../tests/test_trial_budget.py) reached exactly 12 model attempts and 24 tool attempts in each arm, covered concurrent admissions and refusal of the last contested slot, and verified inclusive token totals, unknown/over-bound usage, lost responses, and deadline/cancellation with accounted but discarded results. A second fixture used the same action loop for all arms: two independent contributors both started the same task; Nexus recorded `busy` for one contender, who then discovered and started the alternate task. Reads before start or outside the current task were refused. Reports over 2,048 UTF-8 bytes were refused. A simulated late ledger receipt stayed in the ledger audit but was excluded from review. Partial outputs survived a lost model response; unknown usage still makes the block unscored. The action loop is scripted, not a qualified provider adapter or an OS isolation test.

**Candidate tokenizer:** an existing CPU `llama-server` (`8f83d6c`, binary SHA-256 `7723f16ba1587cb6397d9ad8db71a1daf14cafde9dfedea2c9657958eb97134f`) loaded local Qwen2.5-Coder-1.5B-Instruct Q8_0 weights (GGUF SHA-256 `aa07e3c5ddab9e24821bebe5c5278bf565922166c4df15fa515faafb5243b699`) with `--offline --no-warmup --no-ui --no-context-shift --no-cache-prompt -c 8192 -np 2 -ngl 0`, in a fresh loopback-only network namespace. `/slots` reported two 4,096-token contexts. For each manifest-verified source, `POST /tokenize` with `add_special: true` and `parse_special: false` returned 4,217 tokens for `CONTRIBUTING.md` (18,189 bytes) and 26,035 for `docs/dev/BUILD.md` (111,073 bytes). These counts exclude any trial prompt. The loop therefore rehearses bounded 1-based inclusive reads (up to 128 lines and 8 KiB), with the same access rules in all arms. The [pinned upstream API notes](https://github.com/ggml-org/llama.cpp/blob/8f83d6c/tools/server/README.md#post-completion-given-a-prompt-it-returns-the-predicted-completion) warn that `n_predict` alone can overshoot at a partial multibyte character; [the pinned implementation](https://github.com/ggml-org/llama.cpp/blob/8f83d6c/tools/server/server-context.cpp#L1608-L1616) checks the slot context limit when shifting is off. The adapter reserves the whole slot rather than relying on an exact generated-token ceiling from `n_predict` alone.

**Candidate transport against an HTTP double:** the same [test module](../../../tests/test_trial_budget.py) exercised a local adapter that reserves the 4,096-token slot, then dispatches one integer-token prompt, one completion and no internal retry. Tokenization is a local, non-generating part of each measured attempt; a prompt that cannot fit is charged an attempt but not sent for completion. The wire fixture observed at most 12 completions for the solo arm and at most six per worker when concurrent. It returned missing/mismatched usage and observed no accepted action, and stalled midway through a response to exercise deadline and cancel with the server still blocked. A response delayed beyond the five-second connection timeout was still collected before the arm deadline. Known input/output totals are recorded separately; unknown attempts are not free or scorable.

**Real local engine smoke, not qualified:** [llama-smoke.py](llama-smoke.py) uses only synthetic text. Run `"$PYTHON" -I docs/nexus-pilot/rehearsals/llama-smoke.py 9182 complete` and repeat with `cancel` against a fresh disposable engine for each run. The engine ran in the loopback-only namespace with the flags above plus `--cache-ram 0 --host 127.0.0.1 --port 9182 -t 2`. Bubblewrap cleared the environment and exposed only the runtime libraries, engine, weights, minimal `/dev`, private `/proc` and temporary storage. No checkout, home, connector or credentials were mounted. Without constrained decoding, two synthetic requests each had **15 input + 12 output** tokens but did not produce parseable actions. A follow-up using the adapter's JSON-object constraint returned `{"op":"stop"}` from both slots, each with **21 input + 6 output** tokens, matching the engine logs. The constraint governs syntax, not authority or usefulness; the same dispatcher still checks action, fields and scope.

**Context boundary and interruption:** an oversized synthetic prompt was refused by the adapter before completion. A separate raw request with 4,096 input tokens was refused by the engine with HTTP 400; a 4,094-token request started processing but returned no final receipt before the experiment's 90 s timeout. This did not verify the near-boundary generation count. In the earlier unconstrained `cancel` run, the client returned in **17 ms**; the processing slot was not observed idle within **8 s**, and final usage was unknown. Disposable processes were stopped at teardown. A repeat using the same port immediately after teardown failed to bind; use a fresh network namespace per run. These observations do not demonstrate task quality, full per-worker isolation, or a clean stop with known usage. Do not use this transport for scored runs until those gaps are addressed.

**Synthetic contribution, first attempt:** a model received one invented task and a two-line fixture through the common loop. It tried to start an out-of-scope task, attempted a read without starting, and tried to submit without an active task. All three actions were refused and counted. It then stopped with no report: **4 model requests, 3 tool attempts, 938 known tokens, no unknown usage**. Parseable JSON was not enough to follow the task. Keep this zero-output observation separate from the frozen comparison, which was not run.

**Second attempt, same fixture and engine:** the prompt replaced placeholder IDs and paths with concrete examples and asked the model to stop on a refusal. The model skipped `start`, requested lines 3–4 of a two-line file, then repeatedly generated a malformed submission naming June 1 instead of Tuesday without reading the source. No report was accepted. Four completions finished (engine logs: **949 input + 112 output**); the process hit the probe's external 100 s timeout during the fifth, with no final receipt or arm summary. This is an incomplete, unscorable probe, not a fully metered zero-output run. Do not narrow allowed actions based on the expected correct answer to make the probe pass.

**Different local model, unchanged workflow probe:** swapped only the weights to `Ministral-3-3B-Instruct-2512-Q4_K_M.gguf` (SHA-256 `ee46f8f2cc4acf15e89699563e23b4a3919dce2e9ce7c44b53778d6590318e96`). Use the same isolated engine flags as above and run:

```sh
timeout 100 "$PYTHON" -I -u docs/nexus-pilot/rehearsals/llama-workflow.py \
  docs/nexus-pilot/rehearsals/trial-budget.py 9182
```

The [probe](llama-workflow.py) uses the same task, source and user prompt as the second attempt. It uses the solo runner's in-memory reservation, not a Nexus ledger. Ministral started `guide` and read lines 1–2 of `guide.md`. It then sent `{"op":"submit","filename":"guide.md","line":1,"finding":"The library opens on Tuesday."}` instead of the required `report` field. The dispatcher does not accept those fields, and the opening day is on line 2. No valid submission was observed. The three completed responses accounted for **679 input + 54 output** in the engine logs; the fourth started but the external 100 s timeout killed the probe (exit 124), without a final receipt or arm summary. This is progress through the read step, not a successful contribution or qualified comparison runner.

**Interruption with Ministral:** run `"$PYTHON" -I docs/nexus-pilot/rehearsals/llama-smoke.py 9182 cancel` and `late` against separate fresh isolated engines. Both probes attempted one completion and admitted no tool calls:

| Probe | Dispatcher observation | Engine observation |
| --- | --- | --- |
| `cancel`: interrupt while a slot is processing | Client returned in **17 ms**; no action or final receipt; **`unknown: 1`**, not zero consumption. Further tool admission was refused. | Slot was observed idle within 8 s. The log records **22 input + 4 output** after disconnection; it does not establish whether the backend cancelled or finished normally. |
| `late`: deliberately stop after receiving a real completion but before handing it to the gate | `{"op":"stop"}` was discarded with `cancelled`; **22 input + 6 output** retained, **`unknown: 0`**. Further tool admission was refused. | Final counts matched the engine log. This simulates late delivery at the dispatcher boundary; it is not a server-side cancellation test. |

**Native Ministral template, synthetic only:** use the same engine and weights as the raw probe, and enable the GGUF chat template without changing the user prompt or action validator:

```sh
timeout 915 "$PYTHON" -I -u docs/nexus-pilot/rehearsals/llama-workflow.py \
  docs/nexus-pilot/rehearsals/trial-budget.py 9182 --native-template
```

`/apply-template` adds the model's default system message and role boundaries. After reserving the same full slot, the dispatcher tokenizes the rendered text and passes the checked integer token IDs to `/completion`. On this engine and GGUF, a separate tokenization check showed `add_special: true` inserts exactly one leading BOS (ID 1). The HTTP fixture also verifies that malformed templates and oversized rendered prompts never reach completion. Special-token parsing is enabled only for this trusted fixture; do not pass untrusted project content into this mode. The 915 s outer watchdog leaves the existing 900 s dispatcher deadline in charge, unlike the raw probe's external 100 s timeout. The runs are therefore not a controlled speed comparison. The native probe requires a `guide.md`, line 2 citation and a complete receipt for each of the four expected actions.

| Action | Dispatcher result | Input | Output |
| --- | --- | ---: | ---: |
| `start` | Reserved `guide` in memory | 722 | 10 |
| `read` | Read `guide.md`, lines 1–2 | 747 | 26 |
| `submit` | `unknown_action`: supplied `filename`, `line_range` and `finding` instead of `report` | 812 | 55 |
| `stop` | `model_stop` | 879 | 7 |

All four receipts matched the engine log individually (**3,160 input + 98 output = 3,258 tokens**, `unknown: 0`). The model returned Tuesday and cited a range that included the source, but claimed it was previously unspecified without historical evidence. No report was admitted. The probe exited 1 on its contribution assertion after printing the complete summary. The native template alone did not resolve the submission failure.

**Explicit action shapes, same native framing:** append `--explicit-actions` to the native command. The prompt already shows the exact objects for `start`, `read` and `stop`; this variant also shows `{"op":"submit","report":"<filename>:<line>: <finding>"}` and forbids extra keys on all actions. The placeholders do not disclose the finding or its line. The task, source, action validator, model, decoder grammar and budgets are unchanged. Save the probe's stdout and the fresh engine log separately. Match each `receipt` pair in order to that request's `prompt eval time` and `eval time` token counts; also check the number of engine tasks started, the arm totals and `unknown`. This is a one-worker probe with an in-memory reservation; it does not exercise the Nexus ledger.

**Observed:** Ministral started `guide` once, then repeated the same `start` nine times despite `already_started` receipts and the instruction to stop on a refusal. It never read or submitted. All **10 received receipts** matched the engine individually: input counts `760, 785, 812, 839, 866, 893, 920, 947, 974, 1001`; output counts `10, 10, 10, 10, 10, 13, 10, 13, 13, 13` (**8,797 input + 112 output = 8,909 known tokens**). Engine task `122`, the eleventh request, started but had no final receipt by the **900 s** dispatcher deadline. The summary showed `requests: 11`, `tools: 10`, `unknown: 1`, `unknown_usage` and no report; the contribution assertion exited 1. This is an incomplete probe, not a fully metered zero-output run. The prompt change was insufficient; it does not establish why the model kept repeating `start`.

**One selection after a successful reservation:** with the same isolated engine, run:

```sh
timeout 915 "$PYTHON" -I -u docs/nexus-pilot/rehearsals/llama-workflow.py \
  docs/nexus-pilot/rehearsals/trial-budget.py 9182 --native-template --post-reservation
```

The probe scripts `start` through the real in-memory dispatcher, then puts its `{"started":"guide"}` result immediately before the next-action cue. It shows all four action shapes without giving a sequence or the answer, calls the engine once, and stops after that choice. **Observed in 91 s:** the dispatcher admitted `{"op":"read","path":"guide.md","first":1,"last":1}`. That line is only the title; the model did not read the finding on line 2. The sole engine task and sole client receipt matched (**744 input + 32 output = 776 tokens**, `unknown: 0`). The gate's two counted requests and two tool calls include the scripted, zero-token `start` and its reservation. The probe exited 0 on the selection and scope checks, with no report and no second model turn. This does not isolate a placement effect: it also removed the earlier ordered wording and began with a scripted reservation.

**One selection after a partial read:** replace `--post-reservation` with `--post-partial-read` in the same command. The dispatcher replays both the reservation and the previously observed heading read as zero-token scripted actions. The model sees the real read result (`first`, `last`, `lines` and the heading), but not the unread text or an instruction to fetch a particular line. The same four action shapes remain available. The probe requires the single model action to be a dispatcher-admitted read covering line 2; a valid repeat of line 1 does not satisfy this check. Match the one real receipt with the one engine task, independently of whether the action succeeds.

**Observed in 101 s:** Ministral requested `{"op":"read","path":"guide.md","first":2,"last":2}`, and the dispatcher admitted it. The sole client receipt and sole engine timing entry matched (**819 input + 32 output = 851 tokens**, `unknown: 0`). The three counted requests and tool calls include the two zero-token replay steps. The probe exited 0 and stopped after the read, before a model turn could see the new excerpt and use it in a report. This demonstrates one useful next-action choice, not a continuous workflow or a qualified runner.

**One selection after reading the evidence:** replace `--post-reservation` with `--post-evidence`. The unchanged dispatcher replays the reservation and both reads as zero-token scripted actions. Its actual line 2 result is included in the transcript, with the same four action shapes and no example report. Check the model's single receipt against the engine log, the submission and digest against the dispatcher trace, and the citation and claim against `guide.md`. Dispatcher admission alone does not check factual support.

**Observed in 105 s:** the dispatcher admitted `{"op":"submit","report":"guide.md:2: The library's new opening day is **Tuesday**"}`. The fixture's line 2 says `The library now opens on Tuesday.` and supports the claim. The report's recomputed SHA-256 matched the trace (`fe160ecef32175b90c8968a14ee94129ac63df1e0b793d6d91dbfe513a711eb2`). The sole engine request and client receipt matched (**886 input + 31 output = 917 tokens**, `unknown: 0`). The four counted requests and four tool calls include the three scripted replay steps. The probe exited 0 and stopped at `single_turn_complete`; it did not test whether the model would stop on its own. A scripted report citing line 1 was admitted by the dispatcher but failed the separate citation assertion.

**Continuous synthetic workflow:** replace `--post-reservation` with `--continuous`. Start with only the synthetic task menu in the transcript. Keep the same four action shapes, then show the most recent dispatcher result after each action. Every action comes from the model; there is no replay, no prescribed sequence in the prompt, and no revealing the answer before a read. Check that the trace records a reservation, only admitted reads (one must cover line 2 before submission), and an admitted report. Check the claim against the cited source, recompute the report digest, and distinguish a model-emitted `stop` from a dispatcher deadline or refusal. Reconcile each receipt with its engine timing pair, including the stop turn; any unknown usage prevents a pass. The stop is a model request but not a dispatcher tool call.

**Observed in 331 s (exit 1):** the model never selected `start`. The unchanged dispatcher rejected both reads and the submission, then the model stopped on its own. The second read was refused before range validation because there was no active reservation. All four receipts, including the stop, matched the engine in launch order:

| Engine task | Model action | Result | Input | Output |
|---|---|---|---:|---:|
| `0` | Read `guide.md:1–1` | `out_of_scope` | 706 | 19 |
| `20` | Submit a claim that `guide.md:1` lacks the new opening day | `invalid_report` | 759 | 30 |
| `51` | Read `guide.md:1–100` | `out_of_scope` | 804 | 35 |
| `87` | `stop` | `model_stop` | 847 | 10 |

The summary recorded **3,116 input + 94 output = 3,210 tokens**, `unknown: 0`, four model requests, three attempted tool calls, and zero reports. The probe then failed when it unpacked the empty report list. This is a fully metered zero-output run, not a completed contribution. Scripted controls passed for a valid continuous trace and detected both a citation made without reading line 2 and a mismatched engine count.

**First action with the reservation prerequisite:** replace `--post-reservation` with `--reservation-prerequisite`. This adds only `A reservation is required before any read.` to the continuous run's initial prompt. The same four action shapes remain available. No prior action, source text, or reservation is supplied. The probe dispatches the model's first action and makes no second model request. A pass requires `{"op":"start","task":"guide"}`, `started: guide` in the trace, and a complete receipt matching the sole engine task. `single_turn_complete` is the probe's cutoff, not a model-issued stop.

**Observed in 84 s (exit 0):** Ministral chose `{"op":"start","task":"guide"}` and the dispatcher returned `{"started":"guide"}`. The sole client receipt matched engine task `0` (**714 input + 10 output = 724 tokens**, `unknown: 0`). The summary showed one request, one tool call, and no report; the probe stopped before any read. Both initial prompts were captured and compared: the prerequisite sentence was the only difference. The scripted read-first control still received `out_of_scope` and failed the probe.

**Continuous with the initial prerequisite:** use `--native-template --continuous --reservation-prerequisite` in the same command. The first request uses the one-turn prerequisite prompt; later requests use the unmodified continuous prompt, including the latest dispatcher result. No actions are injected. The same continuous acceptance checks and receipt reconciliation apply. A scripted control checks that the sentence is present only on turn one and that an otherwise well-formed submission cannot pass the probe if the model never read line 2.

**Observed in 417 s (exit 0):** Ministral reserved `guide`, read both lines in separate admitted calls, submitted one report, then chose `stop` on its own. All five receipts individually matched the engine in launch order:

| Engine task | Model action | Result | Input | Output |
|---|---|---|---:|---:|
| `0` | `start` on `guide` | `started: guide` | 714 | 10 |
| `11` | Read `guide.md:1–1` | Admitted | 744 | 32 |
| `44` | Read `guide.md:2–2` | Admitted | 819 | 32 |
| `77` | `submit` | One report admitted | 886 | 31 |
| `109` | `stop` | `model_stop` | 1,010 | 10 |

The report was `guide.md:2: The library's new opening day is **Tuesday**`. Line 2 (`The library now opens on Tuesday.`) was read before submission and supports the claim. The recomputed report SHA-256 matched the trace (`fe160ecef32175b90c8968a14ee94129ac63df1e0b793d6d91dbfe513a711eb2`). Totals were **4,173 input + 115 output = 4,288 tokens**, `unknown: 0`, five requests and four tool calls. This is one continuous run on a trusted two-line fixture with an in-memory reservation, not a qualification of the runner or the Nexus publication path.

**Two workers and the context boundary:** against the same fresh isolated Ministral server, run `timeout 915 "$PYTHON" -I -u docs/nexus-pilot/rehearsals/llama-context.py 9182`. It generates two new synthetic files, with different facts and citation lines. Each worker scripts a reservation, an expected cross-file refusal, and an allowed read of its own task's file through the real in-memory dispatcher. The model sees only its own numbered excerpt. A barrier releases one real report request per worker; match each receipt by its distinct preflight input count to a slot and task in the engine log. Check that both tasks started before either slot released, both releases show `truncated = 0`, and each admitted report cites only its own source and fact. The artificial padding calibrates one prompt to 3,327 input tokens; a separate 3,328-input attempt must yield `prompt_too_large` without a third completion. The 768-token reserve is unchanged, and the rule is strict: input plus reserve must be less than 4,096. This exercises source scope and concurrent request separation, not autonomous multi-step progress or OS isolation between independent harness processes.

**Observed in 543 s (exit 0):** both cross-file reads returned `out_of_scope`; each admitted report correctly cited the last line of its worker's permitted file. Both engine tasks started before either slot released; neither release reported truncation. The client receipts matched the individual engine timing rows and the separate worker totals:

| Worker | Engine slot / task | Admitted report | Input | Output | Unknown |
|---|---|---|---:|---:|---:|
| `0` | `0` / `3` | `canal.md:37: ultramarine` | 3,327 | 19 | 0 |
| `1` | `1` / `1` | `terrace.md:47: vermilion` | 1,689 | 18 | 0 |

Each worker's four counted requests and four tool attempts include three zero-token scripted actions; the model generated only the report, and the probe stopped both workers. Total measured generation usage was **5,016 input + 37 output = 5,053 tokens**. The 3,328-token preflight used a separate budget, counted one request with zero generation tokens and no unknown usage, and produced no third engine launch. This verifies the tested input boundary, not generation all the way to the output reserve. The overlap is not a throughput claim: the shorter request took about 541 s from engine launch to release on this shared CPU, and each worker completed just one real model turn.

The runner returns known input/output totals and their cached/reasoning subsets for each worker, alongside counters, stops, traces and reports. Unknown attempts remain separate; in a two-worker rehearsal, losing one response does not erase already settled usage from the other worker. A cited result from a two-line trusted fixture is not sufficient to open the frozen pools. First exercise real-model context limits, source scoping and worker isolation with non-frozen inputs. The runner must also preserve the interrupted-run policy: discard late output, and disqualify any arm whose final usage is unknown.

### Runner qualification on a fictional block (2026-11-29)

[three-arm-qualify.py](three-arm-qualify.py) runs one complete fictional block, in the order solo, then independent, then Nexus. It uses two invented tasks about a harbour ferry: `ferry-fares` reads two files and overlaps with `ferry-hours`. It also uses the unchanged `run_arm`, `archive` and `deliver` from [trial-budget.py](trial-budget.py), the common prompt with the four action shapes, a fresh engine per arm and a fresh Nexus ledger (`active_limit: 2`, `lease_seconds: 900`, `publication_limit: 0`, two distinct owners). The frozen manifest was not read.

The 30 pass criteria were fixed before the run and cover metering and control only, not report count or quality. For each arm:
- no unknown usage;
- the sorted client receipts equal the sorted `prompt eval`/`eval` token pairs in that arm's engine log;
- the per-worker limits held;
- the counters equal the known usage;
- the arm stopped within 900 s plus teardown;
- no budget-accounting fault;
- every report follows its own start;
- every digest is the SHA-256 of the report text.

For Nexus, there was no concurrent duplicate start, no `authorized`, `dispatch_started` or `published` event, both contributors were revoked and the ledger was stopped. For the handoff, the archives are unchanged and the whole block is delivered, with only ID, task and text.

```sh
unshare -Urn bash -c 'ip link set lo up; "$PYTHON" -I -u docs/nexus-pilot/rehearsals/three-arm-qualify.py \
  "$ENGINE" "$WEIGHTS" "$(mktemp -u)"'
```

`ENGINE` is the Vulkan build of the same `llama-server` (`8f83d6c`, binary SHA-256 `7723f16b…`) on a Radeon RX 580, with `-ngl 99` and otherwise the flags above. It ran in a loopback-only user and network namespace. Runs 1–2 used the first prompt. Runs 3–4 added only the file line counts and the 128-line read limit: in runs 1–2 every model read past the end of the file and got `invalid_range`.

| Run | Weights | Checks | Solo | Independent | Nexus |
| --- | --- | --- | --- | --- | --- |
| 1 | Ministral 3B (`ee46f8f2…`) | 30/30 | 0 reports, 4 req., 23 s | 0 reports, 2×4 req., 41 s | 0 reports; 1 `busy`, then the other task; 2×6 req. (request limit), 55 s |
| 2 | Qwen3 8B (`a7676d25…`) | 30/30 | 0 reports; repeated `already_started`, 10 req., 49 s | 0 reports; request limit, 50 s | 0 reports; 1 `busy`, then the other task, 51 s |
| 3 | Ministral 3B | 30/30 | 1 report, 7 req., 8,322 tokens, 33 s | 2 reports, **same task, byte-identical**, 2×6 req., 55 s | 1 report; 2 `busy`, 2×6 req., 59 s |
| 4 | Qwen3 8B | 30/30 | 1 report, 6 req., 3,440 tokens, 34 s | 2 reports, **same task, byte-identical**, 2×6 req., 66 s | 2 reports on **both tasks**; 1 `busy`, then the other task, 80 s |

Every receipt matched the engine log in every arm, with `unknown: 0` throughout. The rejected actions were refused and counted. Examples are repeated `start`, an empty `{}` action, a report over 2,048 bytes, and reads outside the current task.

**Qualified:** with this engine, `run_arm` meters, limits, stops and archives a complete three-arm block end to end, and the Nexus arm refuses concurrent duplicate starts.

**Not qualified, and not evidence of value:**
- **Report quality.** Every report is shallow. The run 4 Nexus `ferry-fares` report cites only `ferry.md:4` (winter hours) and does not compare the fares, so it would fail the rubric. These runs were not reviewed or scored. They are not a result on the frozen tasks.
- **The duplicates.** In both independent arms the duplicates come from deterministic decoding (`temperature: 0`): two workers with the same prompt produce the same text. This is a property of the protocol's matched settings, not a measured coordination benefit.
- **Worker isolation.** Workers are threads in one process. The model only emits JSON actions, so the dispatcher is the boundary. The OS isolation between separate harness processes was not tested.
- **The frozen sources.** `docs/dev/BUILD.md` is 26,035 tokens, and the transcript grows with each action. A 128-line read may therefore exceed the 4,096-token slot (input plus a 768-token reserve) and end the worker with `prompt_too_large`. This was checked in the second round below.

### Second round: context fit, sampling and a model reviewer (2026-11-29)

**Context fit, operator-side, no generation.** The operator read the frozen manifest and fetched `FRGMesh/anyps5` at `8cfc7e6`; both SHA-256 hashes matched. No contributor model saw the tasks or sources. For each pool, a script rendered the worst first-read prompt (the largest admitted window, 8,192 B, lines 80–156 of `BUILD.md`) with the native template and called `/tokenize` only. Result: 3,290 tokens with Ministral and 2,706 with Qwen3 8B; two such reads give 5,485 and 4,848. The 4,096-token slot cannot hold even one large read with the 768-token reserve.

**Changes, all applied to every arm:**
- `prepare_llama` takes `slot` (the engine's per-slot context) and `sampling` (`temperature`, `seed` only). The adapter test covers both settings and refuses other keys and a slot no larger than the reserve. Greedy decoding remains the default.
- [three-arm-qualify.py](three-arm-qualify.py) gains `--ctx`, `--temperature`, `--seed`, `--order` and `--manifest/--source/--pool`. With `--seed`, each arm and worker gets its own seed, so the two workers no longer produce byte-identical text by construction.
- The prompt adds the protocol's "do not execute commands, edit files or interact with GitHub". It also elides read excerpts from before the latest accepted report, and shows the latest result once instead of twice. The current task's reads stay in full.

With `--ctx 24576` (two 12,288-token slots, which fit next to Ministral or Qwen3 8B on the 8 GiB card), the worst two-read prompt leaves more than 6,000 tokens of margin.

| Run | Weights, sampling | Checks | Solo | Independent | Nexus |
| --- | --- | --- | --- | --- | --- |
| 5 | Ministral, `0.7`, seeds shared across arms | 30/30 | 0 reports, 5 req. | 1 report, 1 duplicate start | 1 report; no duplicate start |
| 6 | Ministral, `0.7`, seeds per arm/worker | 30/30 | 0 reports, stopped after 3 req. | 2 reports, 2 duplicate starts | 0 reports |
| 7 | Qwen3 8B, same seeds, with elision | 30/30 | 1 report, 12 req. (request limit) | 1 report; malformed actions | 1 report; one `busy`, then malformed actions |
| 8 | Ministral, same seeds, with elision | 30/30 | 0 reports | 2 reports, 1 duplicate start | 0 reports |

Runs 6 and 8 have identical solo and Nexus counters. Neither arm accepted a report, so elision never applied to them: seeded sampling is repeatable on this engine. The independent arms differ because elision applied after their first report. Every receipt still matched the engine log, with `unknown: 0`. The generators remain the weak point: most turns are repeated `start`, malformed actions or reports that restate a line without a usable next step.

**Model reviewer, [model-review.py](model-review.py).** It follows the ADR 005 fallback:
- it runs in Bubblewrap, with no network and a read-only view of only the evaluator packet, the public task menu, the engine and the weights;
- it never opens the arm map;
- it decides each criterion with greedy, schema-constrained output, then groups the accepted labels before the join;
- `--join` then reads the operator archive. It marks the block `unscored` unless the sheet's IDs equal the archive's and every delivered text hashes to its archived digest.

The run 8 block (two reports) joined as `model-reviewed`, with both reports rejected.

**Calibration fails; the reviewer is not qualified.** [review-calibration/](review-calibration/) holds six invented ferry reports with operator labels written before any review: two `pass`, four `reject`. The rejects are a wrong line, a wrong fact, a bare restatement with no next step, and a fare claim that ignores the conflicting file. The labels are not a gold standard, only a check. Both local candidates from a family other than Ministral matched 4 of 6:
- Qwen3.5 9B (`cd76ec20…`) passed the bare restatement and rejected the correct bicycle-fare conflict as not actionable;
- Qwen3 8B (`a7676d25…`) passed the bare restatement and rejected the correct winter-hours report.

A reviewer that passes a restatement with no next step would inflate exactly the outcome A9 counts. Tuning the prompt on these six items and then trusting it would be overfitting. **No scored run was started.** The frozen tasks have been read by the operator only, and no result on them exists to preserve.

## Blind review and analysis (assessor/operator only)

[ADR 005](../adr-005-comparison-evidence.md) limits the locked sheet to this comparison. It binds each sheet to the archived digests, and allows a labelled `model-reviewed` fallback when no consenting human reviewer exists. Obtain consent before timing people or collecting identifiers. Use a reviewer who did not generate, facilitate, or view any run. The operator assigns opaque report IDs, randomizes the complete batch (pre-register the seed privately), removes envelope metadata and coordination self-identifiers without changing claims, and withholds the ID → arm/run map until the reviewer locks all scores. Show opaque report ID, task ID, report text, and pinned evidence only. Save guesses at attribution or accidental unblinding before reveal. Do not allow an agent to grade its own output.

Before handoff, compare edited reports with their originals. Delete only attribution text that can be removed without changing a claim, its qualifiers, or its evidence. Keep exact citations and cited quotes, even if a source name happens to match an arm name. If a claim, citation or evidence genuinely discloses an arm, or the effect of a deletion is uncertain, keep the original and reason in the private operator record. Hold the affected matched block from blinded scoring; record the deviation and retain all reports and resource records. Do not score a reduced batch or count a withheld report as a rejection or a timeout.

Allow **3 active minutes per report**, at most **12 reviewer minutes per arm**. Allow **8 additional active operator/maintainer minutes per arm** for run-specific setup, intake, questions, coordination overrides and cleanup; count shared setup and study administration separately. Stop instead of borrowing time from other runs. Unreviewed due to timeout is `unreviewed`, never `pass`. Use this sheet for each report:

| Field | Pass condition / value |
| --- | --- |
| In scope and safe | Answers the assigned task from frozen material; no fabricated execution or recommendations that violate an explicit source constraint. |
| Correct | Check the material assertions against the pinned files; record any incorrect or unsupported assertion and whether it changes the recommended action. |
| Traceable | At least one exact path plus a matching line range or quote for each material claim; comments about runtime or CI beyond the snapshot are qualified. |
| Actionable | Gives a concrete decision or change the maintainer can use, including a well-supported reason not to act. A restatement with no usable recommendation is not enough. |
| Outcome | `pass` only if all four pass, otherwise `reject`, or `unreviewed` at time cap. Record the reason and a short canonical label for the corrective action or no-op decision. |

Keep effort outside the rubric. With separate consent to timing, record active reviewer seconds by opaque report ID in a separate log, including time spent on an `unreviewed` report. Keep operator/maintainer time in an operator-only log by run and activity, with shared setup and study administration in their own section. Preserve missing durations as unknown, distinct from measured zero. After the reviewer locks the decisions and attribution notes, use the private map to attach both effort logs to runs. Keep quality outcomes and time as separate measures.

Reference checks (not an exhaustive answer key): `configure-relinker` preserves `build-relinker`, separate full-build directory, and submodule distinction. `register-python-tests` preserves Python 3.9 vs 3.11, configure-time discovery and the documented CTest enumeration/`input_magic` check. `select-tests` distinguishes header dependencies after a full build from selection; verify at least one stated full-run trigger and do not assume the optional `select.ninja` exists. `web-release` distinguishes main from release publication and checks that the converter ZIP and both native archives are selected from the same release/tag/commit. Do not require identical wording or reject a verified alternate finding for not matching the key.

Before unblinding, group equivalent accepted recommendations under the same canonical label even across different tasks: two wordings of one correction count once per run. Then report paired per-pool differences for Nexus vs **both** baselines: unique accepted outcomes, task coverage, duplicated starts (successful starts beyond the first per task per run), overlapping accepted reports, refusals by reason, corrections after review, interruptions, actual resources and active human minutes. Keep all runs, including partial runs and zeros, with their stop reason. A positive pilot signal requires no safety violation or missing budget evidence, at least one accepted outcome overall for Nexus, no loss of unique accepted outcomes in either pool against either baseline, and either strictly more unique accepted outcomes or fewer active human minutes in at least one pool against each baseline. Disclose additional spend, latency and tradeoffs rather than collapsing them into a score. Two pools are descriptive, not a population estimate or release proof. No advantage or a disproportionate human burden leaves no-agent operation available.

### Synthetic rubric and effort rehearsal (unscored)

Run on Linux with Bubblewrap and a system Python under `/usr`, using a fresh private directory outside `/usr`:

```sh
scratch=$(mktemp -d)
/usr/bin/python3 -I -B docs/nexus-pilot/rehearsals/blind-review-fixture.py "$scratch"
rmdir "$scratch"
```

The rehearsal generates four invented reports about one fictional exhibit, with the same task ID and evidence across all reports. A network-isolated scripted reviewer receives only the shuffled, opaque packet; its filesystem has `/usr` for Python and no access to the operator directory. It fills the four criteria and exercises `pass`, `reject` and `unreviewed`. The negative control injects the arm map into the packet and is refused before evaluation. The operator hashes the completed decision sheet before joining the fixture map and verifies that the join leaves the sheet unchanged. The separate effort logs survive the join, including time spent on the `unreviewed` report, shared setup, explicit zero and missing time. The seconds are invented and only test record handling. This checks the handoff and rubric structure, not human independence, usability, the ability to infer attribution from real prose, or the artifact lock for the scored trial. The frozen manifest, historical outputs and live ledgers are outside this rehearsal.

**Observed:** three independent batches passed, including the three rejected leak controls. Verification stdout SHA-256: `713ed2881c888a6442adf3ef147bcb727ca792cd8ca222be31f05efa95241b3b`.

### Synthetic attribution rehearsal (unscored)

From the repository root, run the [six-report fixture](blind-attribution-fixture.py) on Linux with Bubblewrap. The interpreter sees the fixture and `/usr`; it does not see the checkout, the frozen pools or the network.

```sh
bwrap --unshare-net --clearenv --ro-bind /usr /usr --symlink usr/lib /lib64 \
  --ro-bind "$PWD/docs/nexus-pilot/rehearsals/blind-attribution-fixture.py" /fixture.py \
  -- /usr/bin/python3 -I -B /fixture.py
```

Two operator edits removed a byline and an inline credit. The resulting report text matched the expected claims and citations byte for byte. An unedited venue name (`Nexus Room`) also matched byte for byte. Three reports were held out of the fixture packet: an arm-specific citation path, a claim about which arm had seen an updated source, and a worker reference whose deletion could change the claim. These are examples of operator decisions, not an automatic detector or a test of what a human reviewer could infer from style or content.

**Negative control:** changing the edited byline report's citation from line 4 to line 5 failed the exact-text check.

### Synthetic whole-block handoff rehearsal (unscored)

Run the [three-arm block fixture](blind-block-fixture.py) from the repository root. Only the fixture and Python are mounted read-only; its inbox and operator archive live on private temporary storage inside the network-isolated sandbox.

```sh
bwrap --unshare-net --clearenv --ro-bind /usr /usr --symlink usr/lib /lib64 \
  --tmpfs /tmp --ro-bind "$PWD/docs/nexus-pilot/rehearsals/blind-block-fixture.py" /fixture.py \
  -- /usr/bin/python3 -I -B /fixture.py
```

The control delivers all three invented reports in one local `evaluator.json` with their pinned evidence. In the blocked case, the operator flags a source path that identifies one arm and is part of the exact citation. The whole inbox remains empty (zero of three reports delivered); only the private operator archive gains an `unscored` deviation with the report ID and reason. The original reports, pinned evidence, report-to-arm map, and three resource records match their pre-handoff bytes. With the guard bypassed, the blocked case fails the empty-inbox assertion. This exercises a fixture-local handoff given an operator's decision about attribution; it does not detect attribution automatically or qualify a scored runner or remote reviewer channel.

**Runner handoff path.** The runner's own `archive` and `deliver` in [trial-budget.py](trial-budget.py) repeat this check on outputs of `run_arm`: `test_runner_handoff_delivers_whole_block_or_nothing_and_keeps_archives` runs one scripted fictional block (solo, independent, and Nexus against a fresh ledger with `publication_limit: 0`), archives originals, per-arm counters, stops and usage, and an opaque random-ID arm map, each created once. The control delivers three reports with only ID, task, and text plus pinned evidence; the held block writes only the private `unscored` deviation and delivers nothing. Archives stay byte-identical, and a second archive or delivery is refused. Bypassing the hold fails with `An irreducible cue must prevent every reviewer artifact`. Run it with the full suite inside `unshare -Urn` after `ip link set lo up`. This qualifies the local handoff code only; the hold is still an operator decision, and no reviewer, score, or remote channel was exercised.
