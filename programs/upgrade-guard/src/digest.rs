//! What a one-time key signs:
//!
//!   keccak256(DOMAIN || action u8 || cluster || guard program id || guard || target program || epoch u32
//!             || leaf u32 || expires_at i64 || payload)                                  integers little-endian
//!
//!   action 1 ProposeUpgrade       buffer (32) | code_hash (32) | spill (32)
//!          2 ProposeSetAuthority  new_authority (32), zero = make the program immutable
//!          3 Cancel               -
//!          4 Rotate               new_root (32)
//!
//! DOMAIN = keccak256("everleaf/solana-upgrade-guard/v1"). The Leaf Vault uses another domain and its keys another
//! derivation domain, so a signature is never valid for both.

use leaf_wots::hash::keccak;

pub const DOMAIN_LABEL: &[u8] = b"everleaf/solana-upgrade-guard/v1";

pub const ACTION_PROPOSE_UPGRADE: u8 = 1;
pub const ACTION_PROPOSE_SET_AUTHORITY: u8 = 2;
pub const ACTION_CANCEL: u8 = 3;
pub const ACTION_ROTATE: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ProposeUpgrade {
        buffer: [u8; 32],
        code_hash: [u8; 32],
        spill: [u8; 32],
    },
    ProposeSetAuthority {
        new_authority: [u8; 32],
    },
    Cancel,
    Rotate {
        new_root: [u8; 32],
    },
}

impl Action {
    pub fn tag(&self) -> u8 {
        match self {
            Action::ProposeUpgrade { .. } => ACTION_PROPOSE_UPGRADE,
            Action::ProposeSetAuthority { .. } => ACTION_PROPOSE_SET_AUTHORITY,
            Action::Cancel => ACTION_CANCEL,
            Action::Rotate { .. } => ACTION_ROTATE,
        }
    }

    /// The only actions a reserved leaf may sign.
    pub fn is_management(&self) -> bool {
        matches!(self, Action::Cancel | Action::Rotate { .. })
    }

    pub fn payload(&self, out: &mut [u8; 96]) -> usize {
        match self {
            Action::ProposeUpgrade {
                buffer,
                code_hash,
                spill,
            } => {
                out[..32].copy_from_slice(buffer);
                out[32..64].copy_from_slice(code_hash);
                out[64..].copy_from_slice(spill);
                96
            }
            Action::ProposeSetAuthority { new_authority } => {
                out[..32].copy_from_slice(new_authority);
                32
            }
            Action::Cancel => 0,
            Action::Rotate { new_root } => {
                out[..32].copy_from_slice(new_root);
                32
            }
        }
    }
}

/// The leaf and expiry every signed action carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signed {
    pub leaf: u32,
    pub expires_at: i64,
}

pub fn domain() -> [u8; 32] {
    keccak(&[DOMAIN_LABEL])
}

pub fn digest(
    cluster: &[u8; 32],
    program_id: &[u8; 32],
    guard: &[u8; 32],
    target: &[u8; 32],
    epoch: u32,
    signed: &Signed,
    action: &Action,
) -> [u8; 32] {
    let mut payload = [0u8; 96];
    let n = action.payload(&mut payload);
    keccak(&[
        &domain(),
        &[action.tag()],
        cluster,
        program_id,
        guard,
        target,
        &epoch.to_le_bytes(),
        &signed.leaf.to_le_bytes(),
        &signed.expires_at.to_le_bytes(),
        &payload[..n],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_changes_the_digest() {
        let s = Signed {
            leaf: 1,
            expires_at: 100,
        };
        let a = Action::ProposeUpgrade {
            buffer: [1; 32],
            code_hash: [2; 32],
            spill: [3; 32],
        };
        let d = digest(&[0; 32], &[1; 32], &[2; 32], &[3; 32], 0, &s, &a);
        assert_ne!(d, digest(&[9; 32], &[1; 32], &[2; 32], &[3; 32], 0, &s, &a));
        assert_ne!(d, digest(&[0; 32], &[9; 32], &[2; 32], &[3; 32], 0, &s, &a));
        assert_ne!(d, digest(&[0; 32], &[1; 32], &[9; 32], &[3; 32], 0, &s, &a));
        assert_ne!(d, digest(&[0; 32], &[1; 32], &[2; 32], &[9; 32], 0, &s, &a));
        assert_ne!(d, digest(&[0; 32], &[1; 32], &[2; 32], &[3; 32], 1, &s, &a));
        assert_ne!(
            d,
            digest(
                &[0; 32],
                &[1; 32],
                &[2; 32],
                &[3; 32],
                0,
                &Signed { leaf: 2, ..s },
                &a
            )
        );
        assert_ne!(
            d,
            digest(
                &[0; 32],
                &[1; 32],
                &[2; 32],
                &[3; 32],
                0,
                &Signed {
                    expires_at: 101,
                    ..s
                },
                &a
            )
        );
        let b = Action::ProposeUpgrade {
            buffer: [1; 32],
            code_hash: [2; 32],
            spill: [4; 32],
        };
        assert_ne!(d, digest(&[0; 32], &[1; 32], &[2; 32], &[3; 32], 0, &s, &b));
        // Different actions with the same payload bytes differ by tag.
        let r = Action::Rotate { new_root: [5; 32] };
        let p = Action::ProposeSetAuthority {
            new_authority: [5; 32],
        };
        assert_ne!(
            digest(&[0; 32], &[1; 32], &[2; 32], &[3; 32], 0, &s, &r),
            digest(&[0; 32], &[1; 32], &[2; 32], &[3; 32], 0, &s, &p)
        );
    }
}
