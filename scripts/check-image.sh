#!/bin/sh
# Inspect the pushed digest under the image's own default user, without host mounts.
set -eu
case "$1" in base|nexus) ;; *) exit 1 ;; esac
test "${#2}" = 71
printf '%s\n' "$2" | grep -Eq '^sha256:[0-9a-f]{64}$'
docker run --rm --network=none --read-only --cap-drop=ALL --security-opt=no-new-privileges \
    --tmpfs /tmp:rw,noexec,nosuid,nodev,size=32m --entrypoint /bin/sh -i \
    "ghcr.io/forgemesh-io/$1@$2" -es -- "$1" "${GITHUB_REF_NAME:?}" <<'SMOKE'
test "$(id -u)" = 1000
test "$(forgemesh --version)" = "forgemesh ${2#v}"
forgemesh verify --help >/dev/null
forgemesh next --help >/dev/null
python -m forgemesh --help >/dev/null
python -m pytest --version
if [ "$1" = nexus ]; then
    actionlint -version
    shellcheck --version
fi
SMOKE
