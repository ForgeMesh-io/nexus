"""Run untrusted build/test commands in a locked-down container.

Defaults: no network, no capabilities, no privilege escalation, read-only root
filesystem, non-root user, CPU/memory/pids limits, and only a throw-away copy
of the workspace mounted. Never the home directory, the Docker socket or any
credential. Docker is not a hard security boundary (see THREAT_MODEL.md).
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

DIGEST_REF = re.compile(r"^([a-z0-9.-]+(:[0-9]+)?/)?[a-z0-9._/-]+(:[\w.-]+)?@sha256:[0-9a-f]{64}$")
MEMORY_RE = re.compile(r"^[1-9][0-9]*[bkmg]?$")
FORBIDDEN_MOUNTS = ("/var/run/docker.sock", "/run/docker.sock")
IGNORED_ENTRIES = (".git", ".venv", ".env", ".env.*", ".ssh", ".gnupg", ".aws", "*.pem", "*.key", "__pycache__")


def _render_nodes() -> list[tuple[Path, int]]:
    dri = Path("/dev/dri")
    if not dri.is_dir():
        raise RuntimeError("no DRM render nodes available")
    nodes = []
    for entry in sorted(dri.iterdir()):
        if entry.name.startswith("renderD") and entry.name[7:].isdigit():
            nodes.append((entry, entry.stat().st_gid))
    if not nodes:
        raise RuntimeError("no DRM render nodes available")
    return nodes


def docker_args(image: str, workspace: Path, cmd: list[str], *, cpus: float = 2, memory: str = "4g",
                pids: int = 512, network: bool = False, timeout_s: int = 3600, gpu: bool = False) -> list[str]:
    if not DIGEST_REF.match(image):
        raise ValueError("image must be pinned by digest: name@sha256:<64 hex>")
    if cpus <= 0 or pids <= 0 or timeout_s <= 0 or not MEMORY_RE.match(memory):
        raise ValueError("invalid sandbox limits")
    ws = Path(workspace).resolve()
    home = Path.home().resolve()
    if ws == home or ws in home.parents or str(ws) in FORBIDDEN_MOUNTS:
        raise ValueError(f"refusing to mount {ws}")
    if any(ch in str(ws) for ch in (',', '"', '\n', '\r')):
        raise ValueError("unsupported temporary workspace path")
    args = ["docker", "run", "--rm", "--init", "--pull", "never",
            "--network", "bridge" if network else "none",
            "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
            "--read-only", "--tmpfs", "/tmp:rw,nosuid,size=2g", "--tmpfs", "/home/forge:rw,nosuid,size=1g",
            "--user", "1000:1000", "--cpus", str(cpus), "--memory", memory, "--memory-swap", memory,
            "--pids-limit", str(pids), "--stop-timeout", "10",
            "--env", "HOME=/home/forge", "--workdir", "/work",
            "--mount", f"type=bind,src={ws},dst=/work"]
    if gpu:
        # Vulkan needs render nodes only, never raw /dev/dri or card* control nodes.
        for node, gid in _render_nodes():
            args += ["--group-add", str(gid), "--device", str(node)]
    return args + ["--entrypoint", "timeout", image, "-k", "10", str(timeout_s), *cmd]


MAX_OUTPUT_BYTES = 1024 * 1024


def _drain_bounded(stream, limit: int = MAX_OUTPUT_BYTES) -> str:
    chunks: list[bytes] = []
    total = 0
    while True:
        chunk = stream.read(8192)
        if not chunk:
            break
        if total < limit:
            take = min(len(chunk), limit - total)
            chunks.append(chunk[:take])
            total += take
    return b"".join(chunks).decode("utf-8", errors="replace")


def run(image: str, source: Path, cmd: list[str], **kw) -> subprocess.CompletedProcess:
    """Copy ``source`` into a fresh temporary workspace and run ``cmd`` there."""
    if not shutil.which("docker"):
        raise RuntimeError("docker is not installed")
    with tempfile.TemporaryDirectory(prefix="forgemesh-ws-") as tmp:
        ws = Path(tmp) / "work"
        shutil.copytree(source, ws, symlinks=True, ignore=shutil.ignore_patterns(*IGNORED_ENTRIES))
        # Avoid world-writable modes when current UID matches container UID 1000.
        mode = 0o755 if hasattr(os, "geteuid") and os.geteuid() == 1000 else 0o777
        os.chmod(ws, mode)
        args = docker_args(image, ws, cmd, **kw)
        proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        assert proc.stdout is not None and proc.stderr is not None
        import concurrent.futures
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f_out = pool.submit(_drain_bounded, proc.stdout)
            f_err = pool.submit(_drain_bounded, proc.stderr)
            out_s, err_s = f_out.result(), f_err.result()
        rc = proc.wait()
        return subprocess.CompletedProcess(args, rc, out_s, err_s)
