#!/usr/bin/env bash
# Run from a checkout next to the two host repositories.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p fixreagent-cli
target=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
export FIXREAGENT_BIN="$target/debug/fixreagent"
for host in fixtester fixsim; do
    git -C "../$host" rev-parse HEAD
    manifest="adapters/$host/Cargo.toml"
    cargo fmt --manifest-path "$manifest" --check
    cargo test --manifest-path "$manifest"
done
