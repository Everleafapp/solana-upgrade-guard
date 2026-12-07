# 2026-12-07: two clean builds, same bytes

`./scripts/verify-build.sh`: the guard built twice, each time in a new empty target folder, from the same commit.

| | |
|---|---|
| cargo-build-sbf | 4.0.0 |
| platform-tools | v1.53 (rustc 1.89.0) |
| leaf-wots | Everleafapp/leaf-vault-solana at f1792e6 (git dependency, Cargo.lock pinned) |
| build 1 `upgrade_guard.so` SHA-256 | `5ae496b9b510de49f5dcc9980055f31a37025c9522718b6f7d617db332968cc0` |
| build 2 `upgrade_guard.so` SHA-256 | `5ae496b9b510de49f5dcc9980055f31a37025c9522718b6f7d617db332968cc0` |
| result | identical |

A third build, from a fresh clone in a different folder with the same cargo-build-sbf 4.0.0, gave the same
`5ae496b9…8cc0`. The same commit built with cargo-build-sbf 4.5.0 (platform-tools v1.57, the one in the Agave 4.4.2
release bundle) gives other bytes (`cedae971…a83f`): compare hashes only between builds made with the same toolchain.

What this shows: the build is deterministic on one machine and toolchain, whatever folder it is built in. It does not show that another machine gets
the same bytes; that needs a pinned container build (for example `solana-verify build`), which is not done yet. Anyone
can compare the hash of a deployed guard (`solana program dump` then `shasum -a 256`, trailing zero padding trimmed)
with a build of the tagged commit.

The sample programs from `./scripts/build.sh` on the same run: `guard_sample.so` `0de4dc29…0c29`,
`guard_sample_v2.so` `da51435c…673c`.
