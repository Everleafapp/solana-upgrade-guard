//! The guard account: a PDA of this program that is also the target program's upgrade authority. Fixed size,
//! little-endian.
//!
//!   0   discriminator "LEAFGRD1"   8      174 next_leaf u32           4
//!   8   version u8                 1      178 next_reserved u32       4
//!   9   bump u8                    1      182 delay_seconds i64       8
//!   10  guard_id                  32      190 has_cosigner u8         1
//!   42  cluster                   32      191 cosigner               32
//!   74  target program            32      223 pending kind u8         1
//!   106 root                      32      224 pending account        32   buffer, or new authority
//!   138 pub_seed                  32      256 pending code hash      32
//!   170 epoch u32                  4      288 pending spill          32
//!                                         320 ready_at i64            8
//!                                         328 pending leaf u32        4   size 332, padded to 336

use leaf_wots::hash::keccak;
use leaf_wots::LEAVES;
use solana_program::program_error::ProgramError;

pub const GUARD_DISCRIMINATOR: [u8; 8] = *b"LEAFGRD1";
pub const GUARD_VERSION: u8 = 1;
pub const GUARD_SIZE: usize = 336;
pub const GUARD_SEED: &[u8] = b"guard";
pub const GUARD_ID_LABEL: &[u8] = b"everleaf/solana-upgrade-guard/v1/guard";

/// The last 16 leaves of a tree sign only Cancel and Rotate, so a guard whose normal leaves are spent can still
/// install a new tree.
pub const RESERVED: u32 = 16;
pub const RESERVED_START: u32 = LEAVES - RESERVED;

/// The longest delay Init accepts: one year.
pub const MAX_DELAY_SECONDS: i64 = 365 * 24 * 60 * 60;

pub const PENDING_NONE: u8 = 0;
pub const PENDING_UPGRADE: u8 = 1;
pub const PENDING_SET_AUTHORITY: u8 = 2;

/// guard_id = keccak256(label || cluster || target || first_root || pub_seed || delay i64 || has_cosigner u8 ||
/// cosigner): the guard PDA's seed. Everything that defines the guard is in its address, so nobody can initialise
/// the address with another tree, delay or co-signer.
pub fn guard_id(
    cluster: &[u8; 32],
    target: &[u8; 32],
    first_root: &[u8; 32],
    pub_seed: &[u8; 32],
    delay_seconds: i64,
    cosigner: Option<&[u8; 32]>,
) -> [u8; 32] {
    let (flag, key) = match cosigner {
        Some(k) => ([1u8], *k),
        None => ([0u8], [0u8; 32]),
    };
    keccak(&[
        GUARD_ID_LABEL,
        cluster,
        target,
        first_root,
        pub_seed,
        &delay_seconds.to_le_bytes(),
        &flag,
        &key,
    ])
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub kind: u8,
    /// The buffer (upgrade) or the new authority (zero: make the program immutable).
    pub account: [u8; 32],
    pub code_hash: [u8; 32],
    pub spill: [u8; 32],
    pub ready_at: i64,
    pub leaf: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuardState {
    pub bump: u8,
    pub guard_id: [u8; 32],
    pub cluster: [u8; 32],
    pub target: [u8; 32],
    pub root: [u8; 32],
    pub pub_seed: [u8; 32],
    pub epoch: u32,
    pub next_leaf: u32,
    pub next_reserved: u32,
    pub delay_seconds: i64,
    pub cosigner: Option<[u8; 32]>,
    pub pending: Pending,
}

fn a32(d: &[u8], at: usize) -> [u8; 32] {
    d[at..at + 32].try_into().unwrap()
}
fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}
fn i64_at(d: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

impl GuardState {
    pub fn unpack(d: &[u8]) -> Result<Self, ProgramError> {
        if d.len() != GUARD_SIZE || d[..8] != GUARD_DISCRIMINATOR || d[8] != GUARD_VERSION {
            return Err(ProgramError::InvalidAccountData);
        }
        let cosigner = match d[190] {
            0 => None,
            1 => Some(a32(d, 191)),
            _ => return Err(ProgramError::InvalidAccountData),
        };
        Ok(GuardState {
            bump: d[9],
            guard_id: a32(d, 10),
            cluster: a32(d, 42),
            target: a32(d, 74),
            root: a32(d, 106),
            pub_seed: a32(d, 138),
            epoch: u32_at(d, 170),
            next_leaf: u32_at(d, 174),
            next_reserved: u32_at(d, 178),
            delay_seconds: i64_at(d, 182),
            cosigner,
            pending: Pending {
                kind: d[223],
                account: a32(d, 224),
                code_hash: a32(d, 256),
                spill: a32(d, 288),
                ready_at: i64_at(d, 320),
                leaf: u32_at(d, 328),
            },
        })
    }

    pub fn pack(&self, d: &mut [u8]) -> Result<(), ProgramError> {
        if d.len() != GUARD_SIZE {
            return Err(ProgramError::InvalidAccountData);
        }
        d.fill(0);
        d[..8].copy_from_slice(&GUARD_DISCRIMINATOR);
        d[8] = GUARD_VERSION;
        d[9] = self.bump;
        d[10..42].copy_from_slice(&self.guard_id);
        d[42..74].copy_from_slice(&self.cluster);
        d[74..106].copy_from_slice(&self.target);
        d[106..138].copy_from_slice(&self.root);
        d[138..170].copy_from_slice(&self.pub_seed);
        d[170..174].copy_from_slice(&self.epoch.to_le_bytes());
        d[174..178].copy_from_slice(&self.next_leaf.to_le_bytes());
        d[178..182].copy_from_slice(&self.next_reserved.to_le_bytes());
        d[182..190].copy_from_slice(&self.delay_seconds.to_le_bytes());
        if let Some(c) = self.cosigner {
            d[190] = 1;
            d[191..223].copy_from_slice(&c);
        }
        let p = &self.pending;
        d[223] = p.kind;
        d[224..256].copy_from_slice(&p.account);
        d[256..288].copy_from_slice(&p.code_hash);
        d[288..320].copy_from_slice(&p.spill);
        d[320..328].copy_from_slice(&p.ready_at.to_le_bytes());
        d[328..332].copy_from_slice(&p.leaf.to_le_bytes());
        Ok(())
    }

    /// Drop any pending action; true if there was one.
    pub fn clear_pending(&mut self) -> bool {
        let had = self.pending.kind != PENDING_NONE;
        self.pending = Pending::default();
        had
    }

    /// Install a new tree: epoch + 1, counters reset, nothing pending.
    pub fn rotate(&mut self, new_root: [u8; 32]) {
        self.root = new_root;
        self.epoch += 1;
        self.next_leaf = 0;
        self.next_reserved = RESERVED_START;
        self.clear_pending();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = GuardState {
            bump: 254,
            guard_id: [1; 32],
            cluster: [2; 32],
            target: [3; 32],
            root: [4; 32],
            pub_seed: [5; 32],
            epoch: 6,
            next_leaf: 7,
            next_reserved: RESERVED_START + 1,
            delay_seconds: 86_400,
            cosigner: Some([9; 32]),
            pending: Pending {
                kind: PENDING_UPGRADE,
                account: [10; 32],
                code_hash: [11; 32],
                spill: [12; 32],
                ready_at: 13,
                leaf: 14,
            },
        };
        let mut d = vec![0u8; GUARD_SIZE];
        s.pack(&mut d).unwrap();
        assert_eq!(GuardState::unpack(&d).unwrap(), s);
        d[8] = 2;
        assert!(GuardState::unpack(&d).is_err());
    }

    #[test]
    fn guard_id_binds_every_field() {
        let base = guard_id(&[1; 32], &[2; 32], &[3; 32], &[4; 32], 60, None);
        assert_ne!(
            base,
            guard_id(&[1; 32], &[2; 32], &[3; 32], &[4; 32], 61, None)
        );
        assert_ne!(
            base,
            guard_id(&[1; 32], &[2; 32], &[3; 32], &[4; 32], 60, Some(&[0; 32]))
        );
        assert_ne!(
            base,
            guard_id(&[1; 32], &[9; 32], &[3; 32], &[4; 32], 60, None)
        );
    }
}
