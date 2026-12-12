#!/bin/sh
# Build a preview archive from this checkout; no upload or signing is performed.
set -eu
cd "$(dirname "$0")/.."
host=$(rustc -vV | sed -n 's/^host: //p')
case "$host" in
    x86_64-unknown-linux-gnu) ;;
    *) echo "Unsupported distribution host: $host" >&2; exit 1 ;;
esac

target=${CARGO_TARGET_DIR:-target}
cargo build --locked --release --bin forgemesh --target-dir "$target" --target "$host"
binary=$target/$host/release/forgemesh
version=$("$binary" --version)
name=forgemesh-${version#forgemesh }-$host
mkdir -p "$target/dist"
stage=$(mktemp -d "$target/dist/.stage.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
install -m 755 "$binary" "$stage/$name/forgemesh"
install -m 644 LICENSE docs/INSTALL-CLIENT.md "$stage/$name/"
(
    cd "$stage"
    tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -czf "$name.tar.gz" "$name"
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
    sha256sum --check "$name.tar.gz.sha256"
    mkdir extracted
    tar -xzf "$name.tar.gz" -C extracted
    test "$("extracted/$name/forgemesh" --version)" = "$version"
    "extracted/$name/forgemesh" verify --help >/dev/null
    "extracted/$name/forgemesh" next --help >/dev/null
    test -s "extracted/$name/LICENSE"
    test -s "extracted/$name/INSTALL-CLIENT.md"
)
mv "$stage/$name.tar.gz" "$stage/$name.tar.gz.sha256" "$target/dist/"
printf '%s\n' "$target/dist/$name.tar.gz" "$target/dist/$name.tar.gz.sha256"
