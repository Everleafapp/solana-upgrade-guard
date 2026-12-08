#!/usr/bin/env bash
# Start a fresh local validator with the guard loaded, run e2e/run.mjs, stop the validator.
# Needs: scripts/build.sh run first, the Solana CLI (Agave 4.x with v1 transactions; set SOLANA_BIN to its bin
# folder if it is not on PATH), Node 20.19+ and `npm ci` in e2e/.
set -euo pipefail
cd "$(dirname "$0")/.."
BIN=${SOLANA_BIN:+$SOLANA_BIN/}
cargo build --release -p guard-tool --locked
GUARD=$(${BIN}solana-keygen pubkey target/deploy/upgrade_guard-keypair.json)
LEDGER=$(mktemp -d)
# The test validator turns on every feature, including SIMD-0500 (no new SBPF v0-v2 deployments), which is not active
# on mainnet (read 2026-12-07). cargo build-sbf builds v0 by default, so mirror mainnet and turn that one off.
${BIN}solana-test-validator --ledger "$LEDGER" --reset --quiet --bpf-program "$GUARD" target/deploy/upgrade_guard.so \
  --deactivate-feature B8JJXCy5amZyWG9r7EnUYLwzXSXTxG7GZ1qZ1qggo83g &
VALIDATOR=$!
trap 'rc=$?; kill $VALIDATOR 2>/dev/null || true; wait $VALIDATOR 2>/dev/null || true; rm -rf "$LEDGER"; exit $rc' EXIT
for _ in $(seq 1 60); do ${BIN}solana -u l cluster-version >/dev/null 2>&1 && break; sleep 1; done
echo "validator $(${BIN}solana -u l cluster-version)"
node e2e/run.mjs --rpc http://127.0.0.1:8899 --guard-program "$GUARD" --delay "${DELAY:-8}"
