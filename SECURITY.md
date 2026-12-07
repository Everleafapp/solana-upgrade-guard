# Security

**The Upgrade Guard is beta software. It has not been audited. It is not deployed on any public cluster.** Do not put a
program that holds value behind it before an independent audit.

## Reporting a vulnerability

Email **leaf@everleaf-app.xyz** with a description and, if you can, a failing test. Please do not open a public issue
for anything that could let someone upgrade a guarded program.

## What it guarantees

While the guard holds a program's upgrade authority, the program changes only through an action signed by an unused
one-time key of the guard's current tree, after the delay fixed at creation, and (if a co-signer was set) with the
co-signer's signature. Pending actions are public during the delay and can be cancelled.

## What it does not

- **Off-chain key reuse.** A leaf that signs two different digests leaks enough to forge. The program refuses a used
  leaf but cannot see a signature that was never submitted. Record a leaf as used before releasing a signature.
- **A stolen WOTS secret.** The thief can propose; the delay, the cancel path and the co-signer are the defences.
- **Everything else on Solana.** Validators, fee payers and the co-signer use Ed25519.
- **The guard program's own upgrade authority.** Deploy the guard itself immutable (`--final`), or it is the weakest
  link.

## Quantum framing

WOTS+ and Merkle trees rely only on keccak256 preimage and second-preimage resistance; Grover's algorithm reduces that
to about 128 bits. No Ed25519 key alone can upgrade a guarded program. That is the whole claim.
