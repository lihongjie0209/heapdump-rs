#!/usr/bin/env bash
# Isolated frontend checks without changing the parent-owned workspace lockfile.
set -euo pipefail
query_root=$(cd "$(dirname "$0")/../.." && pwd)
query_temp=$(mktemp -d)
trap 'rm -rf "$query_temp"' EXIT
cp -r "$query_root/crates/heap-query/src" "$query_temp/src"
cp -r "$query_root/crates/heap-query/tests" "$query_temp/tests"
cat > "$query_temp/Cargo.toml" <<'MANIFEST'
[package]
name = "heap-query"
version = "0.1.0"
edition = "2024"
[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
sqlparser = "0.46"
[lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
MANIFEST
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/root/code/heapdump-rs/target/query}"
cargo test --manifest-path "$query_temp/Cargo.toml" -j2
cargo clippy --manifest-path "$query_temp/Cargo.toml" --all-targets -j2 -- -D warnings
# The IR is frozen and owned by the parent; format only frontend-owned files.
rustfmt --edition 2024 --check --config skip_children=true \
    "$query_root"/crates/heap-query/src/{lib,error,lower,oql,sql}.rs \
    "$query_root"/crates/heap-query/tests/*.rs
