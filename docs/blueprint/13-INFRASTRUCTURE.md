# Operating envelope

**Build and test images.** Reuse a digest-pinned common image for the general tools actually shared by participating projects. Extend it once per project with that project's compiler, libraries and test tools; pin the resulting image digest in the project manifest. Do not pull an image for a reading-only task. Keep private resources, credentials and devices out of images. Rebuild and test each affected extension before updating its manifest when the base changes. Notebook sources *Technical Specification, Modules 06–10* and *Pure Rust Roadmap*, milestone 2.1, propose the shared base; their full compiler list is not a prerequisite for the lightweight path.

At `dd0ae85`, `docker/base.Dockerfile` builds the Rust CLI in a separate stage; the final base contains the binary and Python tooling, not the complete Rust or C/C++ compiler suite. `docker/nexus.Dockerfile` and `docker/vie.Dockerfile` extend the base digest passed by `.github/workflows/images.yml`. `docker/orbis.Dockerfile` instead pins Ubuntu 24.04 for the upstream build environment. Prefer extending the common base for new projects, but retain a documented OS/toolchain exception when sharing it would break reproducibility. Measure cold download size, warm layer reuse and time to a first passing check before moving compilers into the common layer.

**Today:** public native workflow continues on Actions/Git/Pages. Opt-in pilot on one Linux host: one project ledger on a local filesystem; user-owned constrained workers; CLI and loopback participant API; optional stdio MCP or loopback Streamable HTTP; operator invokes an isolated publisher only for an approved action. No persistent inference service required. No public inbound network route. Enabling public HTTPS/OAuth is a separate product release requiring audience-specific tokens, auth at every operation, scoped discovery, revocation, transport limits and actual client interoperability tests. Do not forward participant credentials to a forge or treat loopback integration as hosted authentication.

```mermaid
flowchart TB
  subgraph Host[Project-controlled host]
    I[Operator CLI] --> DB[(SQLite on local disk)]
    M[Local MCP bridge] --> API[Participant API]
    API --> DB
    W[Publisher with narrow credential] --> DB
    DB --> S[Restricted stopped snapshot]
  end
  subgraph Workers[Separate execution principals]
    C[Client or human] --> M
    X[Disposable check workspace]
  end
  W -->|approved comment and receipt| GH[GitHub]
  GH -->|public native events| J[Git journal via Actions]
  J -->|public summary only| Site[Static registry portal]
```

Transactional writes are short. Network calls happen outside SQLite transactions. A job can be **admitted once locally** without exactly-once remote delivery. Separate retryable reads from non-idempotent writes: cap retries with jitter/deadline, honor provider retry/reset hints, persist cursors and deduplicate on receipt. Coalesce reads by repository, base and policy version; never coalesce authorizations. On provider outage stop dispatch, keep approved work local. On loss of local authority stop granting; disconnected workers may draft but cannot spend capacity. Rate-limit by project and role before expensive work. Do not broadcast heartbeats to GitHub. A stuck review competes for capacity intentionally; show age and allow manual decline rather than silently dropping it.

**Observability:** durable audit is authoritative for who approved what. Traces correlate ingestion → claim → check → review → dispatch with pseudonymous project-local IDs. Metrics: intake denials by reason, current WIP and review age, stale leases, retries/429s, lock-wait p95, restore time, uncertain grants, token/cost completeness and human minutes. Keep labels low-cardinality; redacted logs have short retention. Alert on actual consequences (uncertain external effect, exceeded quota, broken restore, stalled authorized work), not on idle agents. Limit collection and allow self-hosted local inspection without telemetry export.

**Financial control:** ledger bounds accepted work and publications, not inference on an unmanaged laptop. Distinguish known spend, conservative reservations, externally donated resources and unknown cost. Per-task total = model input/output and retries + runner/CI time + storage/egress + reviewer and operator active time at stated rates. Report both totals and physical units; do not price volunteer time at zero. A hard inference budget needs a trusted dispatcher on every model request with reservation, settlement, stop and backend receipts. Missing usage stops an instrumented trial; cancellation of a client request does not prove backend cancellation. Select model by allowed data location first, capability/context and checkability second, remaining latency/cost third. If no allowed route fits, return unserviceable; do not silently send source elsewhere.

**Recovery:** stop intake and external sends; snapshot SQLite through its backup API on local disk, protect backup keys separately, restore to a new location disconnected from publishing. Check integrity, FK consistency, last audit sequence, consent version, quota, owner revocations and stopped state. Recover any hot rollback journal using a writable copy before read-only inspection. Reconcile irreversible effects using read-only forge receipts; a backup can predate a send or deletion. When external history or deletion/revocation history is incomplete, that restored instance remains non-publishing; start a new explicitly authorized epoch only after operator reconciliation. Record achieved recovery point/time on representative storage. Proposed pilot service objective: losing the host may interrupt intake, never authorize a second publication. No HA or numeric RTO promised without an operator agreement.

**Scale triggers:** first reduce useless tasks and cap review WIP. Shard by independent project/host before introducing a shared service. If measured lock waits dominate end-to-end latency despite short writes or approved recovery objectives require multiple writer hosts, test a transactional server DB with equivalent uniqueness/fencing against the same fault suite. A broker handles transport, not admission consistency. Add queues/workers only for slow isolated jobs; add orchestration platforms only after operator load and fleet size justify maintaining them. No network filesystem for the SQLite writer. Federation, if needed, exchanges opt-in public evidence with verifiable provenance, never leases, credentials or global votes.
