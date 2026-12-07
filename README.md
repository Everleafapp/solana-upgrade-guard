# Upgrade Guard for Solana

A Solana program that holds another program's **upgrade authority** and lets it change only with a hash-based
one-time signature, after a **public delay**, with a **cancel** path and an optional **co-signer** (for example a
Squads vault).

> **Beta. Not audited. Local validators only, not deployed on any public cluster.** Do not put a program that holds
> value behind it before an independent audit. See [SECURITY.md](SECURITY.md).

## Why

Almost every Solana program can be upgraded by one Ed25519 key or a multisig of Ed25519 keys. Whoever holds the
upgrade authority can replace the program and everything it controls. Solana addresses are public keys, so a large
enough quantum computer running Shor's algorithm could derive those keys; a thief does not need to wait for one. The
guard puts the authority behind:

1. a **WOTS+ one-time signature** (keccak256, w = 16, a tree of 4,096 keys), whose security rests on the hash, not on
   elliptic curves;
2. a **delay** fixed when the guard is created, during which the pending upgrade, including the hash of the new code,
   is public;
3. a **cancel** that any unused one-time key can sign, and a veto for the co-signer;
4. an optional **co-signer** that must also approve the execution.

## Who it is for

Teams that run an upgradable program and want upgrades to be slow, visible and not decided by one classical key,
without giving up the ability to fix bugs. Users can check a guarded program's pending action and code hash during the
delay.

## How it works

| step | who | what |
|---|---|---|
| Init | owner | in one transaction: loader `SetAuthority` to the guard PDA, then `Init` (tree root, public seed, delay, co-signer) |
| Propose | owner signs offline, anyone submits | `ProposeUpgrade(buffer, code hash, spill)` or `ProposeSetAuthority(new key or none)`; starts the delay |
| Watch | anyone | read the guard account: pending action, buffer, code hash, ready time |
| Cancel | owner (one-time key) or co-signer | clears the pending action |
| Execute | anyone after the delay (plus the co-signer if set) | the guard re-checks the buffer hash and CPIs the loader, signing as the PDA |
| Rotate | owner | moves to a new key tree; reserved leaves keep this possible when the tree runs out |

The design, every check and what is signed: [docs/DESIGN.md](docs/DESIGN.md).

The signature scheme comes from the `leaf-wots` crate in
[Everleafapp/leaf-vault-solana](https://github.com/Everleafapp/leaf-vault-solana), pinned by commit, under this
program's own key domain, so a secret used for a Leaf Vault yields different keys here.

## Measured (local validator, 2026-12-07)

| | |
|---|---|
| Signed proposal | one 2,887-byte v1 transaction (SIMD-0385) |
| Execute (upgrade CPI, 13.8 KB sample program, cargo-build-sbf 4.0.0) | 16,959 CU (14,752 CU for the 10.5 KB build from cargo-build-sbf 4.5.0) |
| End to end: deploy, hand over, propose, cancel, refusals, upgrade | PASS, [runs/2026-12-07-local-validator-e2e.md](runs/2026-12-07-local-validator-e2e.md) |

## Quick start

Requires Rust 1.95 (pinned in `rust-toolchain.toml`), the Solana CLI (Agave 4.x; the e2e needs v1 transactions, tested
with 4.4.2) and Node 20.19 or later. The workspace expects `leaf-vault-solana` next to this repository only if you
switch the `leaf-wots` dependency to a path; by default it is fetched from GitHub at a pinned commit.

```sh
./scripts/build.sh                 # guard + sample v1 + sample v2 into target/deploy/
cargo test                         # unit tests + litesvm program tests (real upgrades)
(cd e2e && npm ci && npm test)     # v1 transaction layout
./scripts/e2e.sh                   # local validator end to end (SOLANA_BIN=<agave>/bin if not on PATH)
./scripts/verify-build.sh          # two clean builds, same hash
```

The hashes in `runs/` come from cargo-build-sbf 4.0.0 (platform-tools v1.53). Another platform-tools version produces
other bytes, so compare hashes only between builds made with the same one.

`tools/guard-tool` computes keys, code hashes, guard addresses and signed instruction data:

```sh
cargo run --release -p guard-tool -- keys --seed-file my.seed          # root and public seed (keep the seed offline)
cargo run --release -p guard-tool -- code-hash --file new.so --len <buffer data bytes>
cargo run --release -p guard-tool -- sign --seed-file my.seed --epoch 0 --leaf 0 --expires <unix> \
  --program <guard program> --guard <guard> --target <target> --cluster <genesis hash hex> \
  --action propose-upgrade --buffer <buffer> --code-hash <hex> --spill <address>
```

It does not track used leaves: never sign two different actions with one leaf.

## Status and limits

- Not deployed anywhere public. A devnet deployment needs devnet SOL from a faucet that requires a person.
- The co-signer is tested with an ordinary key. A Squads vault signs the same way through the Squads program, but no
  test runs through a deployed Squads program.
- The guard program itself must be deployed immutable, or its own upgrade authority becomes the weak point.
- Loader v4 programs are not supported.

## License

MIT. See [LICENSE](LICENSE).
