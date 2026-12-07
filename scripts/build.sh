#!/usr/bin/env bash
# Build the guard and both versions of the sample program into target/deploy/.
#   upgrade_guard.so        the guard
#   guard_sample.so         sample v1 (the program that gets upgraded)
#   guard_sample_v2.so      sample v2 (the upgrade)
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build-sbf --manifest-path programs/sample/Cargo.toml --features v2 -- --locked
cp target/deploy/guard_sample.so target/deploy/guard_sample_v2.so
cargo build-sbf --manifest-path programs/sample/Cargo.toml -- --locked
cargo build-sbf --manifest-path programs/upgrade-guard/Cargo.toml -- --locked
shasum -a 256 target/deploy/*.so
