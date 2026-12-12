#!/usr/bin/env bash
set -euo pipefail
query_root=$(cd "$(dirname "$0")/../.." && pwd)
query_temp=$(mktemp -d)
trap 'rm -rf "$query_temp"' EXIT
mkdir -p "$query_temp/crates"
cp -r "$query_root/crates/heap-query" "$query_temp/crates/heap-query"
cp -r "$query_root/crates/heap-query-exec" "$query_temp/crates/heap-query-exec"
cat > "$query_temp/Cargo.toml" <<'MANIFEST'
[workspace]
members = ["crates/heap-query", "crates/heap-query-exec"]
resolver = "2"
[workspace.package]
version = "0.1.0"
edition = "2024"
license = "Apache-2.0"
[workspace.dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
[workspace.lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
MANIFEST
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/root/code/heapdump-rs/target/query}"
cargo test --manifest-path "$query_temp/Cargo.toml" -p heap-query-exec -j2
cargo clippy --manifest-path "$query_temp/Cargo.toml" -p heap-query-exec --all-targets -j2 -- -D warnings
rustfmt --edition 2024 --check "$query_root"/crates/heap-query-exec/src/*.rs "$query_root"/crates/heap-query-exec/tests/*.rs
