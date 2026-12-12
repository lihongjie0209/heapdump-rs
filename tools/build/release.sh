#!/usr/bin/env bash
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$repo"
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
  printf 'This pinned static archive targets Linux x86_64; use the bundled build on other targets.\n' >&2
  exit 2
fi
duckdb_dir=$(python3 tools/build/fetch_duckdb.py)
export DUCKDB_LIB_DIR="$duckdb_dir"
export DUCKDB_STATIC=1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target/static}"
cargo build -p heap-cli --release --no-default-features --locked -j 2
binary="$CARGO_TARGET_DIR/release/heapdump"
dependencies=$(ldd "$binary")
if [[ "$dependencies" == *libduckdb* || "$dependencies" == *libstdc++* || "$dependencies" == *'not found'* ]]; then
  printf 'Unexpected runtime dependency:\n%s\n' "$dependencies" >&2
  exit 1
fi
env PATH=/nonexistent "$binary" --version
printf 'Built standalone binary: %s\n%s\n' "$binary" "$dependencies"
