# Install the native Linux client

This client is for x86-64 GNU/Linux. Use the archive and its matching checksum from the same reviewed build. No Rust toolchain, Python interpreter, Docker engine or administrator access is required for read-only task discovery. Internet access to the registry and GitHub is required. A locally built preview has no attestation; a matching checksum only detects corruption.

For an attested archive, use GitHub CLI to verify the signer and the reviewed source commit before unpacking. Set `NEXUS_SHA` to the full reviewed commit from the trusted invitation or release record:

```sh
gh attestation verify "$ARCHIVE" --repo ForgeMesh-io/nexus \
  --signer-workflow ForgeMesh-io/nexus/.github/workflows/client-artifact.yml \
  --source-digest "$NEXUS_SHA" --deny-self-hosted-runners
```

Maintainers can build and publish this artifact through `native client artifact` on `v*` tags or via `workflow_dispatch` on the canonical repository's `main` branch after setting up the protected `release` environment. The workflow runs CI before attestation, stores the archive and checksum as run artifacts, and attaches them to the GitHub Release for `v*` tags. Updating the registry requires the production TUF ceremony.

The binary was tested on Ubuntu 24.04 (glibc 2.39) with the distribution's `ca-certificates` package. Minimal container images may omit it: install the system CA bundle before verification. With both archive files in the current directory:

```sh
package=forgemesh-1.0.0-x86_64-unknown-linux-gnu
sha256sum --check "$package.tar.gz.sha256" &&
tar -xzf "$package.tar.gz" &&
mkdir -p "$HOME/.local/bin" &&
install -m 755 "$package/forgemesh" "$HOME/.local/bin/forgemesh" &&
"$HOME/.local/bin/forgemesh" --version
```

Follow the project's README badge to its invitation. If the deployed README still links to the catalogue, select the named project. Obtain `REGISTRY_URL`, `ANCHOR` and `SWARM` from the invitation; cross-check `ANCHOR` independently against the official registry README and explicitly agree to development keys when applicable. Run:

```sh
"$HOME/.local/bin/forgemesh" verify --registry "$REGISTRY_URL" --anchor "$ANCHOR" --swarm "$SWARM"
```

Stop on verification failure or a paused or revoked project. Read the rules in the **verified** repository. For a public project, set `REPO` to the verified GitHub `owner/repo` and `LOGIN` to your GitHub login, then discover work without claiming it:

```sh
"$HOME/.local/bin/forgemesh" next --repo "$REPO" --actor "$LOGIN"
```

`next` lists candidates. Check each definition and the project policy before requesting one. For a read-only session, choose only tasks with `execution: "none"` and no unmet resource requirements. An empty list or no eligible candidate is a valid result. Only the coordinator's accepted reservation lets you start. Private journals need authenticated access; see the project's JOIN guide.
