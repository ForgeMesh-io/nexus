# Executive summary: make outside help worth reviewing

**Decision requested:** accept a narrow product thesis and its tests. Keep ForgeMesh's GitHub-native alpha. Use the separate project-local pilot to find out whether admission before publication and a revision-bound case history improve maintenance work. Defer a platform launch, Rust cutover and hosted service. This is a design proposal, not an approval to operate or migrate either system.

**Nexus in one sentence:** a project invites people and their agents to answer a maintenance question, receives evidence another person can check, and decides whether anything reaches its forge. Later contributors can see what was already established and for which revision. The maintainers own the questions, data, review budget and final decision.

**Why try it?** A contributor can generate a plausible patch much faster than a maintainer can establish whether it solves the right problem. On the existing pilot one patch applied cleanly and was still rejected on semantic review. A second pair of agent eyes alone would not solve that. A bounded, independent check *before* a PR, plus an explanation available to the next contributor, might. An ordinary issue template, a solo assistant or the existing forge workflow may be cheaper and better.

| Evidence available | Decision it supports | What it does not establish |
|---|---|---|
| Live pinned GitHub-native Python workflow, signed development registry and public Pages | Preserve the existing route for projects already using it | Production key custody or participant productivity |
| Distinct local SQLite intake, a verified pilot comment on a consenting fork, a recorded semantic rejection | An attempt can be bounded and an unwanted patch can stop before publication | General uptake, lower review burden or a globally exactly-once publisher |
| Reproduced targeted tests: 73 native Python, 64 pilot Python, 9 Rust; 2 Python and 3 Node registry tests | Specific mechanisms work under the [documented test conditions](02-EXISTING-SYSTEM-AUDIT.md) | Full parity across lineages, secure multi-tenancy or a comparative benchmark |

**What to prove before investing:** at equal aggregate resources, do coordinated workers deliver a unique, correct finding that independent workers miss, or an equivalent result with materially less active human effort? Preserve failures, abstentions and zero-output runs. A historical assessor scored 4/6 in calibration; the frozen pilot is not scored. Recruit an independent assessor and measure human time before interpreting it. Compare the prospective system with human-only, assisted human, strong solo, conventional multi-agent and independent parallel controls.

**If the answer is yes**, add reviewed evidence reuse across releases, then portability and independently tested operations. **If it is no**, keep the useful native workflow or the private receipt format and drop the swarm layer. The [Master Blueprint](NEXUS-MASTER-BLUEPRINT.md) ties that decision to the contracts, six gated phases and ten ordered repository actions.
