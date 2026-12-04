# Reference runtime, operations and collective behavior

**Target contract, not current wire compatibility.** Implement in stages against the pilot; names marked “new” are conceptual until versioned. The minimal kernel admits one bounded need, reserves it, binds the returned artifact to its inputs, records an independent review and stops. Publication is optional. It needs no model, agent daemon, public directory or knowledge database to satisfy those invariants.

```mermaid
flowchart LR
  M[Project maintainer] -->|consent and decisions| O[Operator CLI]
  A[Independent author] -->|scoped tools| B[Participant bridge]
  R[Independent reviewer] --> B
  O --> L[Project authority and local ledger]
  B --> L
  G[Forge: consent, issue, immutable Git objects] -->|allowlisted reads| D[Read adapter]
  D --> L
  L -->|approved inputs only| V[Isolated check]
  V -->|artifact-bound result| L
  L -->|durable grant| P[Separate publisher]
  P -->|single approved effect| G
  G -->|read receipt| P
  P --> L
  L -->|explicitly released projection| U[Read-only export]
```

**Control plane:** project policy, owner enrollment, lease generation, admissible transitions, review capacity, grant accounting, stop and audit. **Data plane:** opted-in source slices, isolated workspaces, artifacts, CI results. Source of truth for code/PR/issue is always the forge; for a private reservation/decision it is that project's local authority. The registry authenticates project metadata and does not mediate either. No worker needs a database handle. The check process gets an immutable input export, never an authoritative checkout with write credentials.

### Interfaces and transaction contract

| Operation | Input and principal | Success and failure semantics |
|---|---|---|
| Propose / admit | Read adapter finds issue at immutable base; maintainer accepts allowed paths, artifact kind, stop condition and max attempts | Observation doesn't enqueue or spend. Project consent version and repository identity bound at admission (target); `add-task` alone is not evidence of consent in the pilot. |
| Discover / claim | Enrolled participant; task ID; capabilities are hints | Filter by project, conflicts, eligibility, WIP and stop. In one short write, verify capacity and set owner, expiry and increasing attempt. Return lease generation. Busy/at capacity is a useful answer; no spinning. |
| Submit | Actor, task, exact lease and bytes | Require current attempt and unexpired lease, size and kind bounds. Digest original bytes; exact duplicate returns same outcome or stable conflict per protocol version, never extra work. No forge side effect. |
| Check / review | Trusted check receipt or independent reviewer, artifact digest, verdict and evidence | A diff must match base/paths before semantic review. Changing a byte voids approval. A missing check is unknown, never pass. Reviewer may return a contradiction; author cannot clear it. |
| Authorize / decline | Maintainer and exact digest; explicit intended destination/body | Final decline ends attempt. Authorization binds project, issue, operation, content and budget. No implicit authorization from positive review. |
| Dispatch / reconcile | Isolated publisher checks current consent, head, human activity, grant and stop | Persist send-start before POST; verify remote identity, target and body. Ambiguous response switches to read-only reconciliation. Uncertain result stays visible; no second POST by timeout. |
| Withdraw / revoke / stop | Owner or maintainer according to role | Revoke future actions. Stop admitting work and block unsent effects. Dispatched work may still complete; reconcile it. Never claim a delivered message was recalled. |

For new mutating client contracts use `(project_id, actor_id, request_id)` scoped deduplication plus payload digest: repeat same payload → same receipt; reuse ID with different bytes → conflict. Persist receipts and the audited transition together; reject incompatible schema versions without side effects. Pilot leases fence stale submissions even before generic request IDs exist. Use repository stable identity plus forge namespace rather than mutable slug alone. No timestamp from a worker grants a lease; authority clock determines expiration. Detect clock regression on startup and suspend lease recycling until checked. Durable facts get a project-local sequence; correlation IDs are diagnostic, not ordering guarantees.

```mermaid
stateDiagram-v2
  [*] --> Offered
  Offered --> Reserved: capacity and consent
  Reserved --> Offered: expired or released within attempt cap
  Reserved --> Submitted: current lease and base
  Submitted --> InReview: required form checks pass
  Submitted --> Closed: check failed or withdrawn
  InReview --> Closed: rejected or withdrawn
  InReview --> Validated: independent pass on digest
  Validated --> Closed: maintainer declines
  Validated --> Granted: explicit authorization
  Granted --> Closed: revoked before send
  Granted --> Sending: preflight and durable intent
  Sending --> Delivered: verified receipt
  Sending --> Uncertain: response missing or ambiguous
  Uncertain --> Delivered: exact remote match
  Delivered --> [*]
  Closed --> [*]
```

Target event envelope: `version, project_id, seq, kind, case_id, attempt, actor_id, owner_id, observed_at, base, artifact_digest?, cause_id?, details`. Never put tokens, full prompts or raw candidate logs in an event. Key facts: `NeedAdmitted`, `LeaseGranted`, `LeaseExpired`, `ArtifactSubmitted`, `CheckRecorded`, `ReviewRecorded`, `DecisionRecorded`, `DispatchStarted`, `ReceiptMatched`, `ProjectStopped`. These names describe the contract, not a request to rename existing JSONL. A case can remain uncertain indefinitely until investigated. The reference ledger can update rows and append audit events in one transaction; full event sourcing is unnecessary. Existing public Git history retains its own fold and version.

```mermaid
sequenceDiagram
  participant W as Worker
  participant L as Ledger
  participant R as Reviewer
  participant H as Maintainer
  participant P as Publisher
  participant G as Forge
  W->>L: claim(T), submit(T, generation, bytes)
  L-->>R: artifact digest and pinned evidence
  R->>L: independent verdict on digest
  H->>L: approve exact report to existing issue
  P->>G: read consent, head and activity
  P->>L: mark dispatch started
  P->>G: post approved body once
  Note over P,G: connection may fail after acceptance
  P->>G: read expected author, marker, body
  P->>L: persist receipt or report uncertain
```
