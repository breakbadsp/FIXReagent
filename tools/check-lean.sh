#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
lean --run verification/ranges/Ranges.lean > "$temp/model" || { cat "$temp/model"; exit 1; }
rustc --edition=2024 verification/ranges/rust.rs -o "$temp/ranges"
"$temp/ranges" > "$temp/rust"
diff -u "$temp/model" "$temp/rust"
echo "Lean proof passed. Rust matched $(wc -l < "$temp/rust") interval cases."
