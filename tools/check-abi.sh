#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release -p fixreagent-ffi
target=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
lib="$target/release"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
compile=("${CC:-cc}" -std=c11 -Wall -Wextra -Werror -Iffi/include ffi/examples/check.c)
"${compile[@]}" "$lib/libfixreagent.a" -ldl -lpthread -lm -o "$temp/static"
"${compile[@]}" -L"$lib" -lfixreagent -Wl,-rpath,"$lib" -o "$temp/shared"
"$temp/static" > "$temp/a"
"$temp/shared" > "$temp/b"
cmp "$temp/a" "$temp/b"
python3 tools/check-abi.py "$lib/libfixreagent.so"
