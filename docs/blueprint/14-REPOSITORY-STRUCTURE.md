# Repository boundaries and reversible migration

Use a **monorepo for the Nexus contract, reference implementation and conformance tests**. Keep separately owned repositories for registry publication and participating projects. A contract change must be testable with all transports in one review; a contributor to the kernel must not thereby obtain signing rights or write access to participating projects. Keep source layout stable until a second caller or a trust boundary justifies moving code. This tree describes ownership and target paths, not an instruction to move files now.

```text
nexus/                                 Apache-2.0; kernel and integrations
  PROTOCOL.md, GOVERNANCE.md            current public protocol and authority
  forgemesh/
    core.py commands.py journal.py      public v1 fold, grammar, Git CAS history
    coordinator.py github.py            GitHub-native ingestion and effects
    scheduler.py capabilities.py        eligibility and recommendations
    config.py schemas/                  trusted task, policy, manifest validation
    registry.py                         TUF client / existing signing helpers
    sandbox.py attest.py                input isolation, check receipts
    pilot.py pilot_cli.py               bounded authority and operator interface
    pilot_http.py pilot_mcp.py          participant transports (no forge grants)
    pilot_discovery.py pilot_github.py  read-only proposals; isolated writer entry
    pilot_patch.py                      isolated form and path checks
    evidence.py                         later: revision-bound evidence lookup
  src/ Cargo.toml Cargo.lock            candidate Rust implementation, not a service
  templates/swarm/ .forgemesh/          onboarding templates and own project policy
  .github/workflows/ docker/            native delivery, CI, pinned validation images
  tests/fixtures/                       replay fixtures alongside the runtime tests
  docs/blueprint/                       proposed reference and decisions
  docs/nexus-pilot/                     pilot ADRs, evidence and rehearsal procedures
    rehearsals/                         frozen benchmark protocol; not installed SDK
  examples/                             later: one inert case export + replay transcript
registry/                              Apache-2.0; independent release boundary
  swarms.json manifests/                display inputs vs targets before signing
  dev_registry.py build_site.py         development metadata and public projection
  site/{metadata,targets,data}/         served trust material vs display snapshots
  site/ .github/workflows/              static UI and publication pipeline
vie/                                   research project, independent governance
  .forgemesh/ research/                 policy/tasks, public findings and matrix
anyps5/                                GPL-2.0 upstream-derived project
  .forgemesh/ .github/workflows/        ORBIS integration and upstream-specific CI
```

`tests/fixtures/` is nested under `tests/`, not a separate top-level fixture store. `pilot*.py`, wheel metadata and `docs/nexus-pilot/` exist in the readiness lineage, not public main on the review date. `src/`, Cargo files and replay fixture exist on the Rust lineage. `evidence.py` and `examples/` above are proposed only if the demonstrated use case needs them; presentation can initially read a signed-off sample in docs. No new repo for an SDK, model wrapper, protocol committee, web backend, infrastructure charts or agents marketplace.

| Boundary / priority | Depends on | Public interface and direction |
|---|---|---|
| Core and schema / P0 | Domain types/time supplied by caller | Public v1 commands, JSON task definitions, journal projection. Fold must not read forge, UI or model. |
| Private authority / P0 | Local disk, validated inputs and identity; reusable policy semantics where contracts agree | Participant/maintainer operations in the runtime chapter. CLI/HTTP/MCP call inward, never one another's policy logic. |
| Forge connector / P0 | Scoped forge API, local intent and receipt operations | Maps issue/base/consent to proposals; writer accepts only authorized intents. Do not import publisher capability into participant execution. |
| Isolated checks / P0 for patches, P1 for execution | Pinned input/export and trusted runner | Returns environment digest, status, scope, evidence. Cannot authorize publication. |
| Memory projection / P1 (after evaluation) | Reviewed records, source reader, project ACLs | Read results with provenance; no path from context retrieval back to policy mutation. CLI shows previous findings first. |
| Registry/site / P0 existing, P2 richer view | Signed targets and separately labeled public read model | Manifest/version and human-readable display. Verification client cannot learn its sole root of trust from the same mutable UI it verifies. |
| SDK/connectors / P2 | Versioned narrow operations and conformance suite | Publish JSON examples/error contracts first. Generate a typed client only after two independent clients need it. Plugins out of process with explicit capabilities, versions, sender identity and limits. |
| Evaluation / P0 | Frozen inputs, reference install, independent receipts | Reads archived bytes, emits blinded comparisons. Runtime never imports grader, expected labels or inference budgets from tests. |
| Project integrations / P0 retain | Explicitly pinned reusable workflow/manifest | Project-specific policy and CI stay local. Protocol must not import VIE/ORBIS build logic. |

```mermaid
flowchart LR
  CLI[CLI / HTTP / MCP] --> K[Bounded operations]
  K --> DB[(Project state)]
  Pub[Publisher] --> K
  Pub --> Forge[Forge API]
  Read[Eligibility reader] --> Forge
  Native[Native coordinator] --> Fold[v1 fold]
  Native --> Git[Git state branch]
  Portal[Static portal] --> Projection[Public read model]
  Eval[Offline assessor] --> Archive[Read-only experiment archive]
```

**Three cycles to prevent in review:** a scheduler must not query the portal and then publish state from its own recommendation; it reads authority state and the portal reads only a projection. The publisher must not invoke the participant API to obtain its own grant; only a maintainer can grant through the authority. The runtime must not import expected answers, scorers or benchmark budgets from the evaluation harness; the harness calls the public operations as an external client. These boundaries can be checked through imports, process credentials and a read-only replay, respectively.
