//! TUF verification of the official registry and a swarm manifest.
//!
//! `tough` performs the TUF checks: root rotation and thresholds, timestamp,
//! snapshot and targets signatures, delegations, expiration and cross-run
//! rollback via the persistent datastore. This module only pins `1.root.json`
//! to the SHA-256 supplied out of band, then reads the already-verified target
//! metadata and downloads the manifest bytes with the hash and length from that
//! signed metadata.
//!
//! Target fetch note: `tough::Repository::read_target` builds consistent
//! snapshot URLs as `<hash>.<full-target-name>` (e.g.
//! `targets/<hash>.swarms/name/manifest.json`). The reference `python-tuf`
//! registry stores `<hash>` in the basename (`targets/swarms/name/<hash>.manifest.json`).
//! We therefore use tough's verified target metadata but fetch the target bytes
//! ourselves, checking the signed SHA-256 and length before parsing. The
//! verification still fails closed.

use anyhow::{Context, Result, bail, ensure};
use jsonschema::Validator;
use serde_json::Value;
use std::{fs, path::Path, sync::LazyLock, time::Duration};
use tough::{ExpirationEnforcement, RepositoryLoader, TargetName};
use url::{Host, Url};

const MANIFEST_SCHEMA: &str = include_str!("../forgemesh/schemas/manifest.schema.json");
/// Protocol version understood by this client (see PROTOCOL.md).
const PROTOCOL: u64 = 1;
/// Upper bound for TUF metadata files, matching tough's default root limit.
const MAX_METADATA: u64 = 1024 * 1024;

static SCHEMA: LazyLock<Validator> = LazyLock::new(|| {
    let schema: Value =
        serde_json::from_str(MANIFEST_SCHEMA).expect("manifest schema is valid JSON");
    jsonschema::draft202012::new(&schema).expect("manifest schema is valid")
});

/// Verify `swarms/<swarm>/manifest.json` through the TUF registry at `registry`,
/// pinned to the SHA-256 `anchor` of `1.root.json`, caching state under `cache`.
pub fn verify(registry: &str, anchor: &str, swarm: &str, cache: &std::path::Path) -> Result<Value> {
    let base = registry_url(registry)?;
    let base = base.as_str().trim_end_matches('/').to_owned();
    let anchor = anchor.trim().to_ascii_lowercase();
    ensure!(
        anchor.len() == 64 && anchor.bytes().all(|b| b.is_ascii_hexdigit()),
        "trust anchor must be a 64-character SHA-256 hex digest"
    );
    ensure!(valid_swarm(swarm), "invalid swarm name");

    // Keep state per anchor so two registries cannot share rollback state.
    let store = cache.join(&anchor[..16]);
    fs::create_dir_all(&store)
        .with_context(|| format!("creating TUF cache {}", store.display()))?;

    let root = trusted_root(&base, &anchor, &store)?;
    let (manifest, versions) = fetch_manifest(&base, &root, &store, swarm)?;
    validate_manifest(&manifest, swarm)?;
    save_versions(&store, versions)?;
    Ok(manifest)
}

/// Version floor persisted between runs. `tough`'s datastore already enforces
/// rollback for signed timestamp/snapshot metadata; this explicit floor makes
/// that guarantee testable and independent of tough's internals.
#[derive(Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
struct Versions {
    root: u64,
    timestamp: u64,
    snapshot: u64,
    targets: u64,
}

fn check_versions(store: &Path, new: Versions) -> Result<()> {
    let path = store.join("versions.json");
    let raw = match fs::read(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let old: Versions = serde_json::from_slice(&raw)
        .with_context(|| format!("parsing rollback state {}", path.display()))?;
    for (role, before, after) in [
        ("root", old.root, new.root),
        ("timestamp", old.timestamp, new.timestamp),
        ("snapshot", old.snapshot, new.snapshot),
        ("targets", old.targets, new.targets),
    ] {
        ensure!(
            after >= before,
            "rollback: {role} version {after} is older than the previously verified {before}"
        );
    }
    Ok(())
}

fn save_versions(store: &Path, versions: Versions) -> Result<()> {
    let path = store.join("versions.json");
    let data = serde_json::to_vec(&versions).context("serializing rollback state")?;
    fs::write(&path, data).with_context(|| format!("writing {}", path.display()))
}

/// Only HTTPS is accepted, with plain HTTP allowed for loopback testing.
fn registry_url(registry: &str) -> Result<Url> {
    let url = Url::parse(registry.trim()).context("registry must be an absolute URL")?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "registry URL must not contain credentials, a query or a fragment"
    );
    match url.scheme() {
        "https" => {}
        "http" if loopback(&url) => {}
        "http" => {
            bail!("registry must use HTTPS; plain HTTP is only accepted for loopback testing")
        }
        other => bail!("unsupported registry scheme {other:?}; use HTTPS"),
    }
    Ok(url)
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

fn valid_swarm(swarm: &str) -> bool {
    let bytes = swarm.as_bytes();
    (2..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Return the bytes of the trusted root. The first run downloads and pins
/// `1.root.json`; later runs continue from the root that tough persisted after
/// the previous verified run, which is what protects root rotation from a
/// rollback to an older key set.
fn trusted_root(base: &str, anchor: &str, store: &Path) -> Result<Vec<u8>> {
    let path = store.join("root.json");
    if path.exists() {
        return fs::read(&path).with_context(|| format!("reading {}", path.display()));
    }
    let bytes = get(&format!("{base}/metadata/1.root.json"), MAX_METADATA)
        .context("downloading 1.root.json")?;
    let got = sha256_hex(&bytes);
    ensure!(
        got == anchor,
        "trust anchor mismatch: expected {anchor}, got {got}. STOP: do not continue."
    );
    fs::write(&path, &bytes).with_context(|| format!("writing {}", path.display()))?;
    Ok(bytes)
}

fn fetch_manifest(base: &str, root: &[u8], store: &Path, swarm: &str) -> Result<(Value, Versions)> {
    let metadata = Url::parse(&format!("{base}/metadata"))
        .with_context(|| format!("invalid registry metadata URL {base}"))?;
    let targets = Url::parse(&format!("{base}/targets"))
        .with_context(|| format!("invalid registry targets URL {base}"))?;
    let name = format!("swarms/{swarm}/manifest.json");
    let target_name = TargetName::new(name.clone())
        .map_err(|e| anyhow::anyhow!("invalid target name {name:?}: {e}"))?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting async runtime")?;
    let (expected, length, consistent, versions) = runtime.block_on(async {
        let repository = RepositoryLoader::new(&root, metadata, targets)
            .datastore(store)
            .expiration_enforcement(ExpirationEnforcement::Safe)
            .load()
            .await
            .context("verifying TUF metadata")?;
        let consistent = repository.root().signed.consistent_snapshot;
        let target = repository
            .targets()
            .signed
            .find_target(&target_name, false)
            .map_err(|_| anyhow::anyhow!("{name} is not signed by the official registry"))?;
        let versions = Versions {
            root: repository.root().signed.version.get(),
            timestamp: repository.timestamp().signed.version.get(),
            snapshot: repository.snapshot().signed.version.get(),
            targets: repository.targets().signed.version.get(),
        };
        Ok::<_, anyhow::Error>((
            target.hashes.sha256.clone().into_vec(),
            target.length,
            consistent,
            versions,
        ))
    })?;

    check_versions(store, versions)?;
    let path = target_path(&name, &expected, consistent);
    let data = get(&format!("{base}/targets/{path}"), length)?;
    ensure!(
        data.len() as u64 == length,
        "{name}: expected {length} bytes, got {}",
        data.len()
    );
    ensure!(
        sha256(&data) == expected,
        "{name}: target SHA-256 does not match the signed metadata"
    );
    let manifest = serde_json::from_slice(&data).with_context(|| format!("parsing {name}"))?;
    Ok((manifest, versions))
}

/// Consistent-snapshot path as served by the `python-tuf` reference registry.
fn target_path(name: &str, digest: &[u8], consistent: bool) -> String {
    if !consistent {
        return name.to_owned();
    }
    let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
    let hashed = format!("{}.{}", hex::encode(digest), file);
    if dir.is_empty() {
        hashed
    } else {
        format!("{dir}/{hashed}")
    }
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .max_redirects(0)
        .build()
        .into();
    let mut response = agent
        .get(url)
        .call()
        .with_context(|| format!("fetching {url}"))?;
    ensure!(
        response.status().is_success(),
        "HTTP {} fetching {url}",
        response.status()
    );
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .with_context(|| format!("reading {url}"))
}

pub fn root_environment(cache: &Path, anchor: &str) -> Option<String> {
    let anchor = anchor.trim().to_ascii_lowercase();
    if anchor.len() < 16 {
        return None;
    }
    let path = cache.join(&anchor[..16]).join("root.json");
    let bytes = fs::read(path).ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    val["signed"]["x-forgemesh"]["environment"]
        .as_str()
        .map(str::to_owned)
}

fn sha256(data: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).to_vec()
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256(data))
}

fn validate_manifest(manifest: &Value, swarm: &str) -> Result<()> {
    if let Err(error) = SCHEMA.validate(manifest) {
        bail!(
            "manifest schema violation at {}: {error}",
            error.instance_path()
        );
    }
    ensure!(
        manifest["swarm"].as_str() == Some(swarm),
        "manifest is for another swarm ({})",
        manifest["swarm"]
    );
    ensure!(
        manifest["protocol"].as_u64() == Some(PROTOCOL),
        "unsupported protocol version {} (this client speaks {PROTOCOL})",
        manifest["protocol"]
    );
    ensure!(
        manifest["status"].as_str() != Some("revoked"),
        "swarm is revoked"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> Value {
        json!({
            "swarm": "rehearsal", "codename": "REHEARSAL", "protocol": 1,
            "status": "alpha", "repository": "https://github.com/ForgeMesh-io/nexus",
            "description": "Test", "instructions": "AGENTS.md",
            "nexus_ref": "0".repeat(40), "images": {}
        })
    }

    #[test]
    fn loopback_http_is_the_only_plain_http() {
        assert!(registry_url("http://127.0.0.1:8080").is_ok());
        assert!(registry_url("http://[::1]:8080").is_ok());
        assert!(registry_url("http://localhost:8080").is_ok());
        assert!(registry_url("https://example.com/registry").is_ok());
        assert!(registry_url("http://example.com").is_err());
        assert!(registry_url("file:///tmp/registry").is_err());
        assert!(registry_url("https://user:pw@example.com").is_err());
        assert!(registry_url("https://example.com?x=1").is_err());
    }

    #[test]
    fn manifest_rules_reject_foreign_swarm_protocol_and_revocation() {
        assert!(validate_manifest(&manifest(), "rehearsal").is_ok());
        assert!(validate_manifest(&manifest(), "vie").is_err());
        assert!(validate_manifest(&json!({"swarm": "rehearsal"}), "rehearsal").is_err());

        let mut future = manifest();
        future["protocol"] = json!(2);
        assert!(validate_manifest(&future, "rehearsal").is_err());

        let mut revoked = manifest();
        revoked["status"] = json!("revoked");
        assert!(validate_manifest(&revoked, "rehearsal").is_err());

        let mut paused = manifest();
        paused["status"] = json!("paused");
        assert!(validate_manifest(&paused, "rehearsal").is_ok());
    }

    #[test]
    fn version_floor_rejects_older_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let versions = Versions {
            root: 1,
            timestamp: 10,
            snapshot: 10,
            targets: 5,
        };
        check_versions(store, versions).unwrap();
        save_versions(store, versions).unwrap();
        check_versions(store, versions).unwrap();
        let older = Versions {
            timestamp: 9,
            ..versions
        };
        assert!(
            check_versions(store, older)
                .unwrap_err()
                .to_string()
                .contains("rollback")
        );
    }

    #[test]
    fn consistent_snapshot_hashes_the_basename() {
        assert_eq!(
            target_path("swarms/rehearsal/manifest.json", &[0xab, 0xcd], true),
            "swarms/rehearsal/abcd.manifest.json"
        );
        assert_eq!(
            target_path("manifest.json", &[0xab], true),
            "ab.manifest.json"
        );
        assert_eq!(
            target_path("swarms/rehearsal/manifest.json", &[0xab], false),
            "swarms/rehearsal/manifest.json"
        );
    }
}
