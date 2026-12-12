#!/usr/bin/env bash
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$repo"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target/native}"
cargo build -p heap-cli --release --no-default-features --locked -j 2
binary="$CARGO_TARGET_DIR/release/heapdump"
dependencies=$(ldd "$binary")
if [[ "$dependencies" == *libduckdb* || "$dependencies" == *libstdc++* || "$dependencies" == *'not found'* ]]; then
  printf 'Unexpected runtime dependency:\n%s\n' "$dependencies" >&2
  exit 1
fi
env PATH=/nonexistent "$binary" --version
printf 'Built standalone binary: %s\n%s\n' "$binary" "$dependencies"
