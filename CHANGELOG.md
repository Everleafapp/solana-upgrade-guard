# Changelog

## 0.1.1 (beta, not audited, 2026-12-08)

- End to end with a real Squads v4 multisig (`scripts/e2e-squads.sh`, `e2e/squads.mjs`): the mainnet Squads v4
  program and its program config cloned into a local validator; a 2-of-3 multisig as the guard's co-signer vetoes one
  upgrade, co-signs another through a vault transaction (Squads -> guard -> loader), takes over the upgrade authority
  through the guard and then upgrades on its own. Refusals recorded in `runs/`.
- `scripts/deploy-devnet.sh`: deploy and run the Squads flow on devnet with a keypair given by env var.
- Scripts take `RPC_PORT` and keep the end-to-end's exit status.
- The program is unchanged (same build hash as 0.1.0 with the same toolchain).

## 0.1.0 (beta, not audited, 2026-12-07)

- Program: Init, Signed (ProposeUpgrade, ProposeSetAuthority, Cancel, Rotate), Execute, CosignerCancel.
- Uses `leaf-wots` from Everleafapp/leaf-vault-solana, pinned by commit, under its own key domain.
- litesvm tests: upgrade after the delay, refusals (replay, tamper, reserved leaf, hash mismatch, foreign buffer,
  wrong buffer or spill, too early, co-signer missing), cancel, veto, hand-over, immutability, rotation.
- `guard-tool`: keys, code hash, guard address, Init data and signed instruction data.
- End-to-end run on a local Agave 4.4.2 validator that upgrades a sample program through the guard (`runs/`).
