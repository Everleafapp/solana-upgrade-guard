# Changelog

## 0.1.0 (beta, not audited, 2026-12-07)

- Program: Init, Signed (ProposeUpgrade, ProposeSetAuthority, Cancel, Rotate), Execute, CosignerCancel.
- Uses `leaf-wots` from Everleafapp/leaf-vault-solana, pinned by commit, under its own key domain.
- litesvm tests: upgrade after the delay, refusals (replay, tamper, reserved leaf, hash mismatch, foreign buffer,
  wrong buffer or spill, too early, co-signer missing), cancel, veto, hand-over, immutability, rotation.
- `guard-tool`: keys, code hash, guard address, Init data and signed instruction data.
- End-to-end run on a local Agave 4.4.2 validator that upgrades a sample program through the guard (`runs/`).
