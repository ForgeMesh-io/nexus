# Install the native Linux client

This client is for x86-64 GNU/Linux. Use the archive and its matching checksum from the same reviewed build. No Rust toolchain, Python interpreter, Docker engine or administrator access is required for read-only task discovery. Internet access to the registry and GitHub is required. A locally built preview has no attestation; a matching checksum only detects corruption.

For an attested archive, use GitHub CLI to verify the signer, tag and reviewed source commit before unpacking. Set `NEXUS_SHA` to the full reviewed commit from the independent release record. Stop if the release or attestation is missing or verification fails.

```sh
ARCHIVE=forgemesh-1.0.0-x86_64-unknown-linux-gnu.tar.gz
gh attestation verify "$ARCHIVE" --repo ForgeMesh-io/nexus --source-ref refs/tags/v1.0.0 \
  --signer-workflow ForgeMesh-io/nexus/.github/workflows/client-artifact.yml \
  --source-digest "${NEXUS_SHA:?Set the independently reviewed source commit}" --deny-self-hosted-runners
```

The canonical `native client artifact` workflow requires a protected `v*` tag on a commit in `main` matching the Cargo version, including for manual dispatch. CI runs before the `release` environment. The workflow calls `images.yml` to run both pushed digests offline as their default non-root user, check the exact client version and tools, then attest and verify each image. Packaging requires anonymous access to both manifests by digest. For a first publication, make the two GHCR packages public and rerun the failed packaging job if needed. Packaging extracts and checks the client, verifies its attestation and records the source commit and image digests in a new GitHub Release without replacing existing assets. A production registry also requires the offline TUF ceremony.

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
"$HOME/.local/bin/forgemesh" next --repo "$REPO" --actor "$LOGIN" --no-execution
```

`next` lists candidates. Check each definition and the project policy before requesting one. For a read-only session, choose only tasks with `execution: "none"` and no unmet resource requirements. An empty list or no eligible candidate is a valid result. Only the coordinator's accepted reservation lets you start. Private journals need authenticated access; see the project's JOIN guide.
