#!/usr/bin/env bash
set -euo pipefail
# Build-time helper. Runtime heapdump only needs the final executable.
if [[ "$(uname -s)" != Linux || "$(uname -m)" != x86_64 ]]; then
    echo 'This pinned helper supports Linux x86_64; use a matching official archive for other targets.' >&2
    exit 2
fi
task_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
task_output="${1:-$task_root/target/duckdb-static-v2.0.1}"
mkdir -p -- "$task_output"
task_archive="$task_output/archive.tar.gz"
curl --fail --location --retry 2 'https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-static-libs-linux-amd64.tar.gz' --output "$task_archive"
printf '%s  %s\n' '2d5655fd5948dfb0cd16df5fc8f7cdf0b37948374cf0629af995cf4a5e3a4c82' "$task_archive" | sha256sum --check --status
tar -xzf "$task_archive" -C "$task_output"
printf 'Build with DUCKDB_STATIC=1 DUCKDB_LIB_DIR=%q cargo build -p heap-cli --release --no-default-features\n' "$task_output"
