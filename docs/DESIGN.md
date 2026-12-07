# Upgrade Guard: design

## 1. Problem

Almost every Solana program is upgradable, and the upgrade authority is one Ed25519 key (or a multisig of Ed25519
keys). Whoever holds it can replace the program, and with it everything the program controls. A quantum computer able
to run Shor's algorithm against Ed25519 could derive that key from its public key, which is on-chain. So could anyone
who steals it today. The guard moves the authority behind a hash-based one-time signature, a public delay and an
optional co-signer.

## 2. How it works

```text
 owner (offline WOTS+ secret)            anyone (relayer)                 co-signer (optional, e.g. a Squads vault)
          |                                     |                                     |
          | sign ProposeUpgrade(buffer, hash,   |                                     |
          |      spill) with leaf i ----------> | Signed tx (v1, ~2.9 KB)             |
          |                                     |---> guard: verify, spend leaf,      |
          |                                     |     pending = upgrade, ready_at     |
          |                 ... public delay: anyone can see the pending upgrade ...   |
          | sign Cancel (leaf j) -------------> | Signed tx  ---> pending cleared      |  CosignerCancel (veto)
          |                                     |                                     |
          |                                     | Execute after ready_at  <-----------| signs Execute if set
          |                                     |---> guard: re-check buffer hash,    |
          |                                     |     CPI loader Upgrade, signed by   |
          |                                     |     the guard PDA                   |
```

- **The guard account is the authority.** A PDA of this program, `["guard", guard_id]`, is the target program's
  upgrade authority. Only this program can sign for it, and it signs only `Upgrade` and `SetAuthority` CPIs to the
  upgradeable loader, only in `Execute`, only for the pending action.
- **guard_id** = keccak256("everleaf/solana-upgrade-guard/v1/guard" || cluster || target || first_root || pub_seed ||
  delay || has_cosigner || cosigner). Every parameter that defines the guard is in its address, so nobody can
  initialise the address with another tree, a shorter delay or no co-signer.
- **Init** checks that the target's program-data account already names the guard as upgrade authority. The owner sends
  the loader's `SetAuthority` and the guard's `Init` in one transaction.

## 3. Signature scheme

The Leaf Vault scheme, from the `leaf-wots` crate of
[Everleafapp/leaf-vault-solana](https://github.com/Everleafapp/leaf-vault-solana) (pinned by commit): WOTS+ over
keccak256, n = 32, w = 16, 67 chains, a Merkle tree of 4,096 one-time keys, 2,528-byte proofs. Keys are derived under
the domain `everleaf/solana-upgrade-guard/v1/`, so a secret also used for a Leaf Vault yields unrelated keys.

Leaves 0..4079 may sign any action, leaves 4080..4095 only Cancel and Rotate, so a guard whose normal leaves are spent
can still move to a new tree. Each region's counter only goes up.

What is signed:

```text
keccak256(keccak256("everleaf/solana-upgrade-guard/v1") || action u8 || cluster || guard program || guard
          || target || epoch u32 || leaf u32 || expires_at i64 || payload)

  1 ProposeUpgrade       buffer || code_hash || spill
  2 ProposeSetAuthority  new_authority (zero: make the program immutable)
  3 Cancel               -
  4 Rotate               new_root
```

## 4. Upgrades

- The buffer must be an upgradeable-loader buffer whose authority is the guard. The loader lets only a buffer's
  authority write to it, and the guard never writes, so the contents are frozen once proposed. (The loader also
  requires the buffer authority to equal the program's upgrade authority, so this is needed anyway.)
- **code_hash** = keccak256 of the buffer's data after its 37-byte header, i.e. the ELF padded with zeros to the
  buffer's size. The guard checks it at proposal and again at execution. `guard-tool code-hash --file x.so --len N`
  computes it for a buffer of N data bytes. With a reproducible build (section 7), anyone can rebuild the source,
  hash it and compare with the pending code hash during the delay.
- **spill** is signed too: the loader sends the buffer's rent there.

## 5. Delay, cancel, co-signer

- Every proposal waits `delay_seconds` (fixed at Init, at most one year). A new proposal replaces the pending one and
  restarts the delay; everything is visible on-chain.
- **Cancel** needs a one-time signature. If the key holder sees a proposal they did not make, a cancel from any unused
  leaf stops it (an attacker who stole the secret could propose again; then Rotate to a new tree from a reserved leaf,
  or rely on the co-signer).
- **Co-signer (optional).** A public key fixed at Init. If set, it must sign Execute and it can cancel on its own
  (`CosignerCancel`), but it can never propose. Set it to a Squads vault address to require the multisig's approval:
  the Squads program signs for its vault PDA when the multisig executes a vault transaction containing Execute or
  CosignerCancel. This repository tests the co-signer with an ordinary key; a run through a deployed Squads program is
  not part of the tests.

## 6. Leaving the guard

`ProposeSetAuthority` hands the authority to another key, or with a zero key makes the program immutable, after the
same delay.

## 7. Reproducible build

`scripts/build.sh` builds with `cargo build-sbf --locked` under the toolchain pinned in `rust-toolchain.toml`.
`scripts/verify-build.sh` builds twice in fresh target folders and compares the hashes; `runs/` records the hashes
and the platform-tools version. For builds that others can repeat on any machine, use `solana-verify build` (Docker
image per Agave version); not done here yet.

## 8. Transaction size

A signed action is about 2,640 bytes of instruction data, so it is sent as a v1 transaction (SIMD-0385, up to 4,096
bytes). `e2e/v1.mjs` builds them. Execute, Init and CosignerCancel are small and fit legacy transactions.

## 9. Not handled

- A target whose program-data authority is changed back by someone else is impossible while the guard holds it; but
  a target whose authority is not the guard is simply not protected: check with `solana program show`.
- Upgradeable loader v4 programs are not supported.
- The Ed25519 relayer and the co-signer remain classical keys; they cannot act alone (the relayer only submits, the
  co-signer only approves or vetoes).
