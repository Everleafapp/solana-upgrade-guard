#!/usr/bin/env bash
# End to end with the real Squads v4 program: start a fresh local validator with the guard loaded and the Squads v4
# program + its program config cloned from mainnet (read only), run e2e/squads.mjs, stop the validator.
# Needs: scripts/build.sh run first, the Solana CLI (Agave 4.x with v1 transactions; set SOLANA_BIN to its bin folder
# if it is not on PATH), Node 20.19+, `npm ci` in e2e/, and network access to a mainnet RPC for the clone
# (CLONE_URL, default https://api.mainnet-beta.solana.com). Nothing is sent to mainnet.
set -euo pipefail
cd "$(dirname "$0")/.."
BIN=${SOLANA_BIN:+$SOLANA_BIN/}
CLONE_URL=${CLONE_URL:-https://api.mainnet-beta.solana.com}
SQUADS=SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf
# Squads' program config PDA, seeds ["multisig", "program_config"] under the Squads program.
SQUADS_CONFIG=BSTq9w3kZwNwpBXJEvTZz2G9ZTNyKBvoSeXMvwb4cNZr
# RPC_PORT (default 8899) moves the validator's ports, to run next to another local validator.
PORT=${RPC_PORT:-8899}
RPC=http://127.0.0.1:$PORT
PORTS=(--rpc-port "$PORT" --faucet-port $((PORT + 1001)) --gossip-port $((PORT - 898)) --dynamic-port-range $((PORT - 897))-$((PORT - 697)))
cargo build --release -p guard-tool --locked
GUARD=$(${BIN}solana-keygen pubkey target/deploy/upgrade_guard-keypair.json)
LEDGER=$(mktemp -d)
# SIMD-0500 (no new SBPF v0-v2 deployments) is not active on mainnet (read 2026-12-07); cargo build-sbf builds v0, so
# turn that one off like mainnet.
${BIN}solana-test-validator --ledger "$LEDGER" --reset --quiet "${PORTS[@]}" --bpf-program "$GUARD" target/deploy/upgrade_guard.so \
  --url "$CLONE_URL" --clone-upgradeable-program "$SQUADS" --clone "$SQUADS_CONFIG" \
  --deactivate-feature B8JJXCy5amZyWG9r7EnUYLwzXSXTxG7GZ1qZ1qggo83g >"$LEDGER/validator.out" 2>&1 &
VALIDATOR=$!
trap 'rc=$?; kill $VALIDATOR 2>/dev/null || true; wait $VALIDATOR 2>/dev/null || true; rm -rf "$LEDGER"; exit $rc' EXIT
for _ in $(seq 1 120); do ${BIN}solana -u "$RPC" cluster-version >/dev/null 2>&1 && break; sleep 1; done
echo "validator $(${BIN}solana -u "$RPC" cluster-version)"
# The exact Squads build under test: SHA-256 of the cloned program's ELF.
${BIN}solana -u "$RPC" program dump "$SQUADS" "$LEDGER/squads.so" >/dev/null
echo "squads v4 program sha256 $(shasum -a 256 "$LEDGER/squads.so" | cut -d' ' -f1), $(wc -c <"$LEDGER/squads.so" | tr -d ' ') bytes"
node e2e/squads.mjs --rpc "$RPC" --guard-program "$GUARD" --delay "${DELAY:-30}" ${OUT:+--out "$OUT"}
