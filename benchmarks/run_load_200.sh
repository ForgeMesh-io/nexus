#!/bin/sh
# Reproducible NX-0005 concurrency benchmark: 200 simulated agents, 50 tasks, 10 coordinators.
set -eu
cd "$(dirname "$0")/.."
cargo run --offline --locked --release --example bench_200_agents
