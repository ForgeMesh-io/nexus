# Nexus: a project decides what help is worth accepting

**Master Blueprint · proposed reference · 2026-11-30.** Research and repository snapshot: 2026-11-29. This document describes a target and the terms on which to reject it. The [audit](02-EXISTING-SYSTEM-AUDIT.md) is the reference for actual implementations and deployment pins. The existing protocol and accepted pilot ADRs retain their own scope until maintainers approve a change.

## What Nexus should become

**Mission:** make outside help worth a software maintainer's time, and preserve the evidence that makes the next contribution easier to judge. **ForgeMesh** is the umbrella community and distribution project. **Nexus** is the open protocol and reference runtime for accepting bounded maintenance work above an existing forge. **A swarm** is one possible way that independent contributors use it; the service may deliberately choose one contributor or none.

The unit of work is a *case*: a named project question, a pinned revision, an attempt, checkable evidence, a review and a disposition. A case can end with “the proposed change would be wrong,” with no PR or public message. That is useful if it spares a maintainer an unnecessary review or prevents a later contributor from repeating the same mistake. The team decides whether that saving actually materialized.

Consider a build guide that appears inconsistent with a project's configuration. A contributor compares the exact revisions and proposes a change. A second person checks whether the difference reflects an intentional build mode. The project can reject a cleanly applying patch, keep the reason privately and later recheck it after the configuration changes. Git and CI already handle source and tests well. The missing candidate capability is controlling the cost of an outside offer **before it reaches the public queue** and preserving the limits of what was established. For a maintainer who can settle the question immediately in an issue, Nexus adds little.

## What the decision rests on

| Evidence class | Supported statement | Decision consequence |
|---|---|---|
| Verified public fact | The public Nexus default at `e1f334c` called pinned Python tooling at `583642c`. Registry Pages served a development anchor. A pilot bot comment exists on a separate consenting fork. | Keep the operational alpha and its pin distinct from experiments. Recheck pins before future releases. |
| Code observation | Native Git is a serialized public journal; the readiness pilot at `2e2bc09` uses SQLite and a separate publisher. Rust at `dd0ae85` has a candidate coordinator but not full command parity. Python's test receipt can name `HEAD` while the sandbox copies local working-tree inputs. | Reuse coordination and intake separately. Correct the evidence boundary before treating a receipt as an exact-revision check. |
| Executed evidence | Targeted native/pilot tests passed; the Rust candidate built and passed its tests offline. The historical wheel suite, host rehearsals and rejected patch have a different provenance. | Evidence for mechanics, not a general assurance or speedup. See [scope, commands and exclusions](02-EXISTING-SYSTEM-AUDIT.md). |
| Inference | Filtering outside work is most valuable where independent offers compete for scarce review attention. A public trigger cannot prevent the traffic that invoked it. | Offer private intake where this matters. An issue template, native GitHub coordination and no-agent operation remain legitimate outcomes. |
| Recommendation | One project authority admits work and grants external effects. Independent people and agent tools supply evidence. The project controls its forge and its data. | One release unit with distinct trust boundaries; no migration to a global orchestrator or shared database. |
| Hypothesis / unknown | Reviewed history may reduce human rework. Shared outcomes may improve allocation. Neither comparative quality nor active human time is known; external demand is unknown. | Require a blinded comparison, later-release reuse check and independent onboarding before widening operations. |

The [source register](SOURCE-REGISTER.md) inventories 177 entries; 36 were retrieved for selective text inspection. The [source analysis](01-SOURCE-ANALYSIS.md) separates firsthand contracts, studies, repeated versions and internal proposals. Pequalnp demonstrates the power of a narrow checker and visible refusals. SocialSwarm demonstrates easy project discovery. Neither demonstrates that a general-purpose maintenance recommendation is correct or worth acting on.

## Architecture retained after critical review

**Maintainer decisions (target behavior, 2026-11-30):** participation starts in a repository whose maintainer has integrated Nexus. A fork may opt in for itself, never for its upstream. A [README badge opens that project's invitation](17-WEBSITE-AND-IDENTITY.md#joining-from-a-project-readme) on the Nexus site. Start with one issue: a project-level advisory model may draft up to three missions for the maintainer to accept, edit or dismiss together. Later it may proactively suggest improvements from project changes, without admitting its own suggestions. See [project planning](08-SWARM-INTELLIGENCE.md). Once a volunteer joins, the default is one admitted mission at a time with **no additional Nexus session cap** until provider quota exhaustion or stop. The volunteer can choose a tighter limit. See [session boundaries](16-DEVELOPER-EXPERIENCE.md). Test that flow on Nexus first with the [single-maintainer rehearsal](15-EVALUATION-AND-BENCHMARKS.md); it does not stand in for independent review.

```mermaid
flowchart LR
  Owner[Project maintainers] -->|scope and review capacity| Authority[Project-local authority]
  Worker[Human or external agent] -->|claim and submit| Authority
  Peer[Separate reviewer] -->|check exact artifact| Authority
  Forge[Existing Git forge and CI] -->|revision and consent| Authority
  Authority --> Ledger[(Private cases and decisions)]
  Ledger -->|reviewed evidence within scope| Worker
  Authority -->|one explicit grant| Publisher[Separate publisher]
  Publisher -->|approved effect only| Forge
  Forge --> Native[Existing native workflow for other cases]
  Native --> Public[(Public Git journal)]
  Public --> Portal[Registry portal]
```

| Component | Responsibility | Boundary that matters |
|---|---|---|
| Consent and read adapter | Identify an actual need, authorized sources, existing activity and immutable base | Discovery, a registry listing or a model suggestion is never an admission or a credential |
| Local authority | Admit, reserve, fence stale workers, cap work through review, bind artifacts/decisions and stop | One writer authority **per case**. Git-native and private modes do not grant simultaneously for the same case |
| CLI and optional HTTP/MCP bridge | Let humans and independent harnesses use the same scoped operations | Basic participation needs no model-provider gateway; participant cannot publish or mint grants |
| Evidence and checks | Keep minimal inputs, outputs, environment and independent verdict. Reuse reviewed records within declared scope | Source belongs to the forge; passing shape, tests or proof checks does not settle project intent |
| Maintainer and publisher | Decide usefulness; separately dispatch an approved effect and verify its receipt | A lost POST response creates uncertainty. Stop and read back; never resend on timeout alone |
| Registry and public read model | Help people find a project and verify signed metadata | Static cards are display data; development signing is not production custody. No private ledger behind the public UI |

**Non-negotiable:** consent before effects; local final authority; exact inputs and independent review for validated claims; bounded work, spend and review load; no implicit permissions; evidence that can outlive a provider and is removable within declared retention limits. Isolate execution from credentials and trusted decisions. Preserve refusals, uncertainty and the ability to leave. [Runtime contracts, event and state diagrams](07-TARGET-ARCHITECTURE.md), [deployment and recovery](13-INFRASTRUCTURE.md) and the [repository/dependency map](14-REPOSITORY-STRUCTURE.md) give the implementer the details.

**Where collective intelligence could arise:** an independent observation by one participant changes what another chooses to inspect or rules out. A revision-bound finding can do that across releases; a shared completion signal can do it inside a task pool. Reserve and check mechanically, let people and models propose hypotheses, and resolve conflicts with independent evidence or recorded human judgment. Do not equate more participants, more votes or more messages with better decisions. Start with ordinary retrieval and a small feed; add graph retrieval or autonomous decomposition only when a measured failure warrants it.

## What to keep, change and decline

Keep native GitHub coordination, public v1 history, TUF verification, project-local policy and the pilot's bounded operations. Improve committed-input validation, disclosure defaults, restore/revocation rehearsals, reviewer calibration and clear participation instructions. Keep the Rust port as a differential-test candidate; language replacement does not solve admission or human effort. The registry and independently governed consumer projects remain separate repositories. Decline a mandatory hosted orchestrator, global reputation system, universal model router and unattended publication. The [disposition table](02-EXISTING-SYSTEM-AUDIT.md) names owners' paths and decision conditions; [D1–D10](21-ARCHITECTURE-DECISION-RECORDS.md) compare the alternatives and identify when to reverse each choice.

## How value is proved or the project narrowed

1. **Mechanics:** predeclare invariants; exercise concurrent claims, stale submissions, wrong-owner review, changed inputs and ambiguous delivery. No unauthorized side effect or disclosure is acceptable. A demonstration is not a comparative trial.
2. **Coordination:** preserve the existing nonpublishing three-arm study. A qualified independent assessor must blind-score unique supported outcomes; both past model assessors failed calibration. Measure total resources and active human minutes, including setup and rejection. Keep partial runs. Compare against both solo and the union of independent workers' accepted findings.
3. **Project value:** separately register human-only, human with LLM, strong solo agent, conventional orchestrator and Nexus arms; include matched projects, independent workers, held-out tasks and a later release. Ablate reservations, shared visibility and memory. Pre-agree what is materially worthwhile. A favorable comparison must survive the project's quality, human-effort, cost and safety criteria.
4. **Durability:** can another steward restore a stopped system, reconcile past effects and withdraw access? Can a new contributor offer useful evidence without operator coaching? Does a maintainer voluntarily invite help again? If only the receipt is useful, retain it and stop developing swarm-specific coordination.

**Largest risks:** the review burden moves instead of shrinking; shared evidence spreads a stale conclusion; an effect escapes consent during a race; backup restoration resurrects a grant; small-team support costs exceed demand. The [second-pass critique](20-RISKS-AND-OPEN-QUESTIONS.md) records how these changed the design and the tests that would invalidate it.

## Build order and navigation

**First decision:** approve the narrow thesis and a nonpublishing validation phase. Identify a project steward, a reviewer and their time ceilings before changing production behavior. Phase 0 settles pins and input integrity; phase 1 tests the existing pilot; phase 2 earns collective behavior and memory; phase 3 earns reliability; phase 4 earns independent implementations; phase 5 studies cross-project exchange only if justified. Stop at any gate where a simpler alternative wins. The [ordered ten actions](19-IMPLEMENTATION-PLAN.md) and [migration/rollback procedure](22-MIGRATION-STRATEGY.md) are the handoff for a later authorized implementation.

| Read for | Chapters |
|---|---|
| Decision and evidence | [00 Summary](00-EXECUTIVE-SUMMARY.md) · [01 Research](01-SOURCE-ANALYSIS.md) · [02 Audit](02-EXISTING-SYSTEM-AUDIT.md) · [03 State of the art](03-STATE-OF-THE-ART.md) · [04 Competition](04-COMPETITIVE-ANALYSIS.md) |
| Why the product exists | [05 Vision](05-PRODUCT-VISION.md) · [06 First principles](06-FIRST-PRINCIPLES.md) |
| How the system works | [07 Target architecture](07-TARGET-ARCHITECTURE.md) · [08 Swarm](08-SWARM-INTELLIGENCE.md) · [09 Memory](09-COLLECTIVE-MEMORY.md) · [10 Reinforcement](10-SOFTWARE-REINFORCEMENT.md) · [11 Collaboration](11-COLLABORATION-AND-GOVERNANCE.md) |
| How to operate and assess it | [12 Trust](12-SECURITY-AND-TRUST.md) · [13 Infrastructure](13-INFRASTRUCTURE.md) · [14 Repositories](14-REPOSITORY-STRUCTURE.md) · [15 Evaluation](15-EVALUATION-AND-BENCHMARKS.md) |
| How to adopt it | [16 Developer experience](16-DEVELOPER-EXPERIENCE.md) · [17 Website and identity](17-WEBSITE-AND-IDENTITY.md) |
| How to invest or exit | [18 Strategic horizons](18-STRATEGIC-ROADMAP.md) · [19 Implementation](19-IMPLEMENTATION-PLAN.md) · [20 Risks and open questions](20-RISKS-AND-OPEN-QUESTIONS.md) · [21 Decisions](21-ARCHITECTURE-DECISION-RECORDS.md) · [22 Migration](22-MIGRATION-STRATEGY.md) |
