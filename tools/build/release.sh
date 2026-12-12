#!/usr/bin/env bash
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$repo"
# Respect Cargo's environment, project and global target-dir configuration.
target_dir=$(cargo metadata --no-deps --format-version 1 --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
cargo build -p heap-cli --release --no-default-features --locked -j 2
binary="$target_dir/release/heapdump"
dependencies=$(ldd "$binary")
if [[ "$dependencies" == *libduckdb* || "$dependencies" == *libstdc++* || "$dependencies" == *'not found'* ]]; then
  printf 'Unexpected runtime dependency:\n%s\n' "$dependencies" >&2
  exit 1
fi
env PATH=/nonexistent "$binary" --version
printf 'Built standalone binary: %s\n%s\n' "$binary" "$dependencies"
