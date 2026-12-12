# How Nexus coordinates work

Each project owns its decisions. The public workflow uses GitHub; the optional private pilot uses one SQLite ledger. They must never grant the same mission. See [D1–D10](docs/blueprint/21-ARCHITECTURE-DECISION-RECORDS.md) for the design trade-offs and [deployment evidence](PROGRESS.md) for the revisions actually checked.

```text
Pages invitation → independent root + verifier → TUF manifest
                                                    ↓
project rules + upstream journal → Rust client → local session
           ↑                                          ↓ one comment
  forgemesh-state ← fast-forward push ← coordinator ← issue inbox
           ↓                                  ↑
   decisions + dashboard                PR metadata and votes
```

## From invitation to decision

1. **Discovery.** [Registry](https://github.com/ForgeMesh-io/registry) cards and statistics are public projections. A copied prompt grants nothing. [`verify.rs`](src/verify.rs) checks the anchor, metadata chain, expiry, version floors and delegated target. The manifest binds repository, instructions, coordinator revision and allowed images.
2. **Selection.** [`config.rs`](src/config.rs) validates policy and task definitions. [`scheduler.rs`](src/scheduler.rs) filters leases, dependencies, available execution modes, declared resources and independent review needs. `next` recommends work; only the project's journal grants it.
3. **Delivery.** [`session.rs`](src/session.rs) stores local scope, destination, deadlines, reservations and receipts. The CLI reserves before sending a comment. A lost response parks the grant; settlement reads the journal without repeating delivery. A session is not an agent runtime. The harness enforces the invitation's one-task stop and provider limits.
4. **Coordination.** The [caller](.github/workflows/forgemesh.yml) pins both the reusable workflow and its tooling checkout. [`coordinator.rs`](src/coordinator.rs) reads configuration, commands and submitted PR metadata, then [`core.rs`](src/core.rs) folds the ordered events. [`journal.rs`](src/journal.rs) publishes a single Git tree by fast-forward push. A competing writer must reload and reconcile. Replies follow publication. Scheduled full scans recover missed inputs; schedules are not latency guarantees.
5. **Review.** The fork holds the candidate. A reviewer compares the exact submitted head with the trusted task. [`sandbox.rs`](src/sandbox.rs) runs container checks without network access; `attest` uses `git archive HEAD` and records results and log hashes. Read-only tasks use diff inspection. Changed heads invalidate votes. A check receipt, independent vote, project approval and observed merge have distinct meanings under the [protocol](PROTOCOL.md).

## Recovery boundaries

| Location | Authority and recovery |
|---|---|
| Project default branch | `.forgemesh/` policy, resources and mission definitions; configuration changes enter the journal through the coordinator. |
| `forgemesh-state/journal.jsonl` | Ordered input history, including commands that can be refused. Replay with `forgemesh status --journal …`. Never reset to undo a decision. |
| `decisions.jsonl`, `state.json`, `dashboard.json` | Derived outcomes, current tasks and aggregates. Compare clocks before combining views. A stale dashboard cannot confirm a lease. |
| `cursor.json` | Operational ingestion and reply state. Preserve it with the branch; it is not reconstructed from votes. |
| Private session file | Local pending action and allowances. Reuse across restarts. A missing file does not cancel a public lease. |
| Private pilot | [`pilot.rs`](src/pilot.rs) owns transactions, fencing and grants. [`pilot_patch.rs`](src/pilot_patch.rs) checks patch scope in Bubblewrap. Loopback HTTP and MCP expose bounded operations. Restore a validated backup into stopped mode and reconcile outstanding sends before reopening. |

## Development and distribution

Rust is the participant CLI and selected coordinator. [`forgemesh/`](forgemesh/) remains the Python compatibility reference and provides registry tooling. Compare implementations on shared fixtures before changing behavior. [`planner.rs`](src/planner.rs) drafts missions and checks drift; local admission does not publish to the journal. [`evidence.rs`](src/evidence.rs) binds observations to revisions and review decisions; a match does not prove reuse helped.

Read-only [CI](.github/workflows/ci.yml) tests the code. The [client](.github/workflows/client-artifact.yml) and [image](.github/workflows/images.yml) workflows use separate publishing permissions. Verify artifact provenance against the workflow and source commit. The offline [production ceremony](docs/KEY_CEREMONY.md) establishes registry trust independently of a successful build or release tag.
