# 2026-12-07: end to end on a local validator, Agave 4.4.2

`SOLANA_BIN=<agave 4.4.2>/bin ./scripts/e2e.sh` after `./scripts/build.sh` (cargo-build-sbf 4.0.0, platform-tools
v1.53). Fresh `solana-test-validator` 4.4.2 ledger, guard loaded with `--bpf-program`, feature
`B8JJXCy5amZyWG9r7EnUYLwzXSXTxG7GZ1qZ1qggo83g` (SIMD-0500, not active on mainnet when read the same day) turned off so
the validator matches mainnet. Throwaway keys and WOTS secret in a temporary folder, deleted at the end. Delay 8 s.

| step | result |
|---|---|
| deploy sample v1 (upgradeable, throwaway authority) | sample says "sample v1" |
| loader SetAuthority to the guard PDA + guard Init, one transaction | upgrade authority is the guard |
| write sample v2 to a buffer, buffer authority set to the guard | 13,808 data bytes |
| ProposeUpgrade, leaf 0 | v1 transaction, 2,887 bytes |
| Cancel, leaf 1 | v1 transaction, 2,758 bytes |
| Execute | refused, NothingPending |
| ProposeUpgrade, leaf 2 | v1 transaction, 2,887 bytes |
| Execute before the delay | refused, NotReady |
| Cancel with leaf 2 again | refused, LeafUsed |
| Execute after the delay | upgraded through a loader CPI signed by the guard PDA, 16,959 CU |
| call the sample | "sample v2" |

Result: PASS. Nothing was sent to any public cluster.
