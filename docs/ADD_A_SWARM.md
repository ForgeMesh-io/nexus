# Adding a swarm

A swarm is one GitHub repository plus a delegated role in the registry.

## 1. Proposal

Open an issue on `ForgeMesh-io/registry` with: name (lowercase), codename (uppercase), objective, repository, licence, legal review (no proprietary SDKs, keys, game data or copyrighted assets), maintainers, and what hardware participants need.

The founder decides. Reasons to refuse: legal risk, no maintainer, no clear objective, duplication of an existing swarm.

## 2. Repository

1. Use a GitHub repository you maintain. If you integrate a fork, the swarm belongs to the fork, not upstream.
2. In its checkout, run `forgemesh init . --swarm <name> --maintainer <github-login> --nexus-ref <reviewed-sha> --objective "<project objective>"`. The SHA must support the reusable workflow's `rust-coordinator` input. See the [native installation guide](../README.md#scaffold-a-new-repository).
3. Review the generated policy and first task, edit the acceptance criteria and run `forgemesh check-config .`. Review the generated workflow and install it on the default branch. The repository owner can commit it through the GitHub web editor if their CLI lacks workflow permission.
4. Apply the repository settings in [MANUAL_STEPS.md](MANUAL_STEPS.md) → "Every swarm repository".
5. Create the coordination issue ("ForgeMesh coordination"), pin it, and lock nothing: comments are the inbox.

If some tasks need private resources or a connected device, follow [Optional project resources](PROJECT_RESOURCES.md). Keep work available to participants without them.

### Draft missions from an existing issue

Once the coordinator has produced its journal, use a checkout whose `origin` is the target repository. Use a reviewed base commit and pass only paths the project has allowed for planning:

```sh
forgemesh plan propose-issue --repo "$REPO" --issue 42 --fetch-issue \
  --base-ref "$BASE_SHA" --path README.md --path 'docs/**' > /tmp/forgemesh-draft.json
```

This reads the issue and the project's journal to generate up to three editable drafts. It does not write task files or comment on GitHub. Put the proposals you accept or edit in the `accept` array of a decision JSON file, their declined IDs in `dismiss`, and copy the draft's `issue_source` object unchanged. Run `forgemesh plan apply --check-issue --decision-file <reviewed-decision.json>` to recheck the issue, journal, and targeted paths before writing the task definitions. Keep edits within the approved paths. Review and land those files through the target repository's maintainer and branch protections; the CLI has no authority to commit them upstream or start work.

## 3. Registry

1. The swarm key holder generates the swarm key (public part only shared).
2. The founder delegates `swarms/<name>/*` to it (`Repo.delegate_swarm`), signing `targets` offline.
3. The swarm key holder signs `swarms/<name>/manifest.json` (schema: `forgemesh/schemas/manifest.schema.json`).
4. Add the swarm to `registry/swarms.json`; the portal shows a card automatically.
5. Once the signed manifest and portal card are published, open the project's invitation and verify it with `forgemesh verify` as described in [JOIN.md](../JOIN.md). Put the project's README badge on the repository only after its invitation resolves to the intended repository.

## 4. Removing a swarm

Set the manifest `status` to `revoked` and republish, then `Repo.revoke_swarm`. Clients refuse it at their next refresh.
