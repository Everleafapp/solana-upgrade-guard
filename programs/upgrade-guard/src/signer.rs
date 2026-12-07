//! Off-chain signer for tools and tests, from the shared `leaf-wots` crate under this program's own key domain
//! ("everleaf/solana-upgrade-guard/v1/", fixed forever). A secret used for a Leaf Vault therefore yields unrelated
//! keys here. Never compiled into the program.
//!
//! ONE USE PER LEAF: a leaf that signs two different digests leaks enough to forge a third.

pub use leaf_wots::signer::{Tree, TreeKey};

pub const KEY_DOMAIN: &str = "everleaf/solana-upgrade-guard/v1/";

/// The key tree of a guard for `epoch` (tree kind 0).
pub fn tree_key(seed: [u8; 32], epoch: u32) -> TreeKey {
    TreeKey::new(KEY_DOMAIN, seed, 0, epoch)
}

/// The public seed of every tree from this secret (the guard stores it at Init).
pub fn pub_seed_of(seed: &[u8; 32]) -> [u8; 32] {
    leaf_wots::signer::pub_seed_of(KEY_DOMAIN, seed)
}
