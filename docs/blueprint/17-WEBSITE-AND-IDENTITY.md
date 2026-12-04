# Public identity: show the work behind a decision

**Brand:** ForgeMesh is the name on the project, license and community. Nexus is the product name on the case, protocol guide and invitation. Name a project and a question before mentioning swarms. The visitor most worth convincing is a maintainer who has just closed a plausible but wrong automated PR. Give that person the evidence and the right to refuse.

**Manifesto:** A project gets to choose where it needs help. A contribution should leave enough evidence for a stranger to check it. Finding out that a change would be wrong is useful work. People who maintain the software decide what reaches it. The record should still be readable when the agent that wrote it is gone.

### Landing page: proposed copy and order

> **Give the next contributor a checked starting point.**  
> Invite help on one maintenance question. Nexus records what was checked, at which revision, and why your team accepted or declined it.  
> **Read a reviewed case** · See how to invite help

1. **Lead with one receipt.** Show a real, permission-cleared finding with project, revision, scoped claim, reviewer decision and source link. Follow it with the historical rejected patch: applicable to the tree, declined on meaning. State what this demonstration proves. Keep an illustrative replay clearly labeled when source material cannot be public.
2. **Show where people decide.** Four steps: invitation, bounded attempt, independent review, project decision. Clicking a step reveals its input, output and who may stop it. Include the no-publication route. The figure should be understandable as a plain ordered list.
3. **Offer two entrances.** “Offer help” leads to a project with an open, reviewable need. “Invite help” explains a single consented issue, scope, review budget and removal. Both expose prerequisites before installation. Link next to them to the read-only manual route.
4. **End with evidence and limits.** Link to dated status by revision, evaluation protocol, security model and development trust-anchor status. Do not place productivity percentages, fabricated live agents or a worldwide activity counter above the fold.

### Information architecture and visual language

#### Joining from a project README

**Maintainer setup (proposed):** offer a GitHub App installation scoped to the selected repository, alongside the existing forge-native setup. Confirm the repository owner's opt-in through the project-controlled integration; installation alone does not authorize work or publication. Once the project is registered, show a ready-to-paste Markdown badge, **“Nexus · Join this swarm”**, and its plain-text link. The maintainer adds it to the README; the integration does not need repository write access just to place a badge.

**Volunteer path:** click the small static badge → land directly on this project's invitation on the Nexus site → copy the invitation into the preferred harness. No catalogue search, GitHub App installation or GitHub login just to read and copy it. Show `owner/repo`, the session default and the copy action together. Resolve the link through the registered project's stable identifier, never a prompt supplied in the URL. A copied badge still identifies the original repository; an enrolled fork gets its own link. If the integration is removed, paused or cannot be verified, explain that on the destination page instead of offering an active invitation. The badge itself is a signpost, not proof of enrollment or current capacity.

| Route (proposed) | Primary question | Data and access |
|---|---|---|
| `/` and `/cases/<id>` | What changed because someone checked this? | Approved public case transcript with permanent source links; no live access to a private ledger |
| `/projects` and project detail | Where is help welcome now? | Existing static registry cards, scope, freshness and independent verification path; distinguish paused, offline, empty and unknown |
| `/how-it-works` | Who can do what? | Step-through case with a trust-boundary overlay: click a role to see permitted operations and denied effects; downloadable text equivalent |
| `/docs` | How do I contribute, review, run or integrate? | Four task-based paths from the [DX guide](16-DEVELOPER-EXPERIENCE.md), contract version and matching release |
| `/research` | What has been demonstrated? | Pinned evidence, scored vs unscored trials, negative results, uncertainty and limitations |
| `/community`, `/security`, `/status` | Who decides, how can I report a problem, and what runs? | Governance, private reporting, current pins, support policy and incident history; retain existing URLs/redirects |

Use the visual grammar of a **reviewed diff**: a stable left column for the claim, a right margin for source and decision, fine connector lines only where one observation supported another. In the header a small split-line mark can depict two independent checks meeting at a decision. Use warm off-white for the page, dark graphite for text, deep blue for sources, a stamped word and icon for each decision. Monospace is reserved for paths, hashes and receipts; use a readable system sans for argument and controls. The distinctive element is the evidence margin, not an animated particle field. Test contrast at 4.5:1 for normal text; never use color, motion or hovering alone to convey a verdict. Keep full hashes copyable, split long paths sensibly, respect reduced motion and support a single-column reading order.

**The operator view, only if needed:** center the page on “needs a human decision.” Show queued, stale, disputed, blocked and uncertain cases, reviewer capacity, known/unknown cost and remaining grant budget. Expand a case into evidence, decisions, participating roles and effects. Show a timeline of actual handoffs for agent interaction; never imply that idle workers represent project ill health. Project health must be a named signal with source, window and missing-data state, not a synthetic score. Public viewers see released cases only. Ship a read-only local table before considering a hosted real-time dashboard.

**Demonstration acceptance:** replay the same approved static data with and without scripts; a newcomer must correctly identify the base revision, distinguish a passing form check from an accepted change, and identify who could publish. If they cannot, simplify the presentation before adding more diagrams. No live installation, inference or GitHub write should be required to see how a case ends.
