#!/usr/bin/env bash
# Deploy to devnet and run the end to end there.
#
#   DEVNET_KEYPAIR=<path to a funded devnet keypair> ./scripts/deploy-devnet.sh
#
# The deployer pays for the program and funds a throwaway payer with 1.5 SOL for the run; the leftover is sent back
# at the end. Devnet only: the script checks the genesis hash and refuses anything else. Program id:
# target/deploy/upgrade_guard-keypair.json (made by scripts/build.sh). Run scripts/build.sh and `npm ci` in e2e/ first.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${DEVNET_KEYPAIR:?set DEVNET_KEYPAIR to the path of a funded devnet keypair}"
BIN=${SOLANA_BIN:+$SOLANA_BIN/}
URL=${DEVNET_URL:-https://api.devnet.solana.com}
[ "$(${BIN}solana -u "$URL" genesis-hash)" = EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG ] || { echo "not devnet" >&2; exit 1; }
echo "deployer balance: $(${BIN}solana -u "$URL" balance --keypair "$DEVNET_KEYPAIR")"
PROGRAM=$(${BIN}solana-keygen pubkey target/deploy/upgrade_guard-keypair.json)
${BIN}solana -u "$URL" program deploy target/deploy/upgrade_guard.so --program-id target/deploy/upgrade_guard-keypair.json \
  --keypair "$DEVNET_KEYPAIR" --upgrade-authority "$DEVNET_KEYPAIR"
${BIN}solana -u "$URL" program show "$PROGRAM"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
${BIN}solana-keygen new --no-bip39-passphrase --silent -o "$WORK/payer.json"
${BIN}solana -u "$URL" transfer --keypair "$DEVNET_KEYPAIR" --allow-unfunded-recipient "$(${BIN}solana-keygen pubkey "$WORK/payer.json")" 1.5 >/dev/null
cargo build --release -p guard-tool --locked
OUT="runs/devnet-$(date -u +%F).json"
node e2e/squads.mjs --guard-program "$PROGRAM" --rpc "$URL" --devnet --payer "$WORK/payer.json" --out "$OUT" || true
${BIN}solana -u "$URL" transfer --keypair "$WORK/payer.json" "$(${BIN}solana-keygen pubkey "$DEVNET_KEYPAIR")" ALL >/dev/null || true
echo "results: $OUT (program $PROGRAM)"
