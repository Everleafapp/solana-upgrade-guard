# 2026-12-08: the guard with a real Squads v4 multisig, local validator (Agave 4.4.2)

`RPC_PORT=38899 OUT=runs/2026-12-08-squads-local.json SOLANA_BIN=<agave 4.4.2>/bin ./scripts/e2e-squads.sh` after
`./scripts/build.sh` (cargo-build-sbf 4.0.0, platform-tools v1.53; guard `5ae496b9…8cc0`, the same hash as 0.1.0).

- Fresh `solana-test-validator` 4.4.2 ledger, guard loaded with `--bpf-program`, SIMD-0500 turned off as on mainnet.
- **Squads v4** `SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf` cloned from mainnet with `--clone-upgradeable-program`,
  plus its program config PDA (`--clone`), read only. The cloned ELF: SHA-256
  `dec8d3e0fae58c7c8f2416e5f67c25e673f047afd6dd2bba4a47e0b29a01d34c`, 1,470,416 bytes (dumped from the local validator).
- Squads client: `@sqds/multisig` 2.1.4. Multisig 2 of 3, time lock 0, no config authority; vault index 0 is the
  guard's co-signer. Guard delay 30 s. Every key and the one-time key secret were throwaway, deleted at the end.
- Signatures, sizes and compute units come from `getTransaction` on the same validator; the full record with
  signatures is [2026-12-08-squads-local.json](2026-12-08-squads-local.json). Squads "execute" rows include the guard
  and loader work done inside the Squads call.

| step | result | bytes | CU |
|---|---|---|---|
| Squads v4 program SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf present (1470416 bytes of program data) | ok |  |  |
| Squads multisigCreateV2: 2 of 3, time lock 0 | ok | 519 | 16560 |
| multisig HPE5dRvaif23d3qEZ8X7Pb223zRBgg82zkoVzA1D6XAg, vault JA4R1xmf8VoYGBFSqU6YmZGvkLHW435j6ZdrqNDxe7Ji | ok |  |  |
| sample deployed 9yqPdgGzwXVbQQTzhtcn5bLKx2FumkbPMS3Amm5mcNa2: Program log: sample v1 | ok |  |  |
| loader SetAuthority to the guard + guard Init (delay 30 s, co-signer = Squads vault) | ok | 483 | 10717 |
| upgrade authority is the guard 7AN5cDowctZHB9oJLTCYW3Tv9qNFZBGmH4NskYQrUw8g | ok |  |  |
| buffer 7FqSENVvbhbM1oGpXYfBJENQB9wSwZyTjRhx2rSUcow1 with sample v2 (13808 bytes), authority = guard | ok |  |  |
| ProposeUpgrade, one-time key leaf 0 (v1 transaction) | ok | 2887 | 102115 |
| CosignerCancel signed by a stranger | refused: guard MissingCosigner |  |  |
| Squads #1 guard CosignerCancel: vaultTransactionCreate + proposalCreate (member 1) | ok | 547 | 43138 |
| Squads #1: approve (member 1) | ok | 341 | 8562 |
| Squads #1: execute with 1 approval of 2 | refused: Squads InvalidProposalStatus |  |  |
| Squads #1: a non-member approves | refused: Squads NotAMember |  |  |
| Squads #1: approve (member 2) | ok | 341 | 9493 |
| Squads #1: execute -> the guard's pending upgrade is cancelled by the multisig | ok | 512 | 23923 |
| guard Execute after the veto | refused: guard NothingPending |  |  |
| ProposeUpgrade with leaf 0 again | refused: guard LeafUsed |  |  |
| ProposeUpgrade, leaf 1 (the delay starts) | ok | 2887 | 99785 |
| Squads #2 guard Execute (upgrade), co-signed by the vault: vaultTransactionCreate + proposalCreate (member 1) | ok | 779 | 44249 |
| Squads #2: approve (member 1) | ok | 341 | 8562 |
| Squads #2: approve (member 2) | ok | 341 | 9493 |
| Squads #2: execute before the guard's delay | refused: guard NotReady |  |  |
| guard Execute after the delay, co-signer account present but not signing | refused: guard MissingCosigner |  |  |
| guard Execute after the delay, a stranger signing as co-signer | refused: guard MissingCosigner |  |  |
| Squads #2: execute after the delay -> guard Execute -> loader Upgrade (Squads -> guard -> loader) | ok | 711 | 46838 |
| sample says: Program log: sample v2 | ok |  |  |
| Squads #2: execute again | refused: Squads InvalidProposalStatus |  |  |
| ProposeSetAuthority to the Squads vault, leaf 2 | ok | 2790 | 101659 |
| Squads #3 guard Execute (set authority), co-signed by the vault: vaultTransactionCreate + proposalCreate (member 1) | ok | 747 | 43460 |
| Squads #3: approve (member 2) | ok | 341 | 8622 |
| Squads #3: approve (member 3) | ok | 341 | 9444 |
| Squads #3: execute -> the upgrade authority moves to the Squads vault | ok | 678 | 38281 |
| upgrade authority is now the Squads vault | ok |  |  |
| Squads #4 loader Upgrade signed by the vault (no guard): vaultTransactionCreate + proposalCreate (member 1) | ok | 716 | 41403 |
| Squads #4: approve (member 1) | ok | 341 | 8562 |
| Squads #4: approve (member 3) | ok | 341 | 9444 |
| Squads #4: execute -> loader Upgrade | ok | 645 | 29441 |
| sample says: Program log: sample v1 | ok |  |  |
| a new guard Init for the program while the Squads vault holds its authority | refused: guard NotTheAuthority |  |  |

Result: PASS. Nothing was sent to mainnet or devnet.
