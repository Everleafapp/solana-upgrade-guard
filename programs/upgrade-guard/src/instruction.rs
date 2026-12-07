//! Instruction data and builders. Byte 0 is the instruction number; integers are little-endian.
//!
//!   0 Init            cluster (32) | first_root (32) | pub_seed (32) | delay_seconds i64 | has_cosigner u8 | cosigner (32)
//!       accounts      guard (w), payer (s, w), target program, target program data, system program
//!   1 Signed          leaf u32 | expires_at i64 | proof (2,528) | action u8 | payload (see digest.rs)
//!       accounts      guard (w), relayer (s); ProposeUpgrade adds the buffer
//!   2 Execute         -
//!       accounts      guard (w), program data (w), target program (w), buffer or new authority (w), spill (w),
//!                     rent sysvar, clock sysvar, upgradeable loader, [co-signer (s)]
//!   3 CosignerCancel  -
//!       accounts      guard (w), co-signer (s)

use crate::digest::{
    Action, Signed, ACTION_CANCEL, ACTION_PROPOSE_SET_AUTHORITY, ACTION_PROPOSE_UPGRADE,
    ACTION_ROTATE,
};
use crate::loader::LOADER_ID;
use leaf_wots::PROOF_BYTES;
use solana_program::{
    instruction::{AccountMeta, Instruction},
    program_error::ProgramError,
    pubkey::Pubkey,
    sysvar,
};
use solana_system_interface::program as system_program;

pub const IX_INIT: u8 = 0;
pub const IX_SIGNED: u8 = 1;
pub const IX_EXECUTE: u8 = 2;
pub const IX_COSIGNER_CANCEL: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardInstruction<'a> {
    Init {
        cluster: [u8; 32],
        first_root: [u8; 32],
        pub_seed: [u8; 32],
        delay_seconds: i64,
        cosigner: Option<[u8; 32]>,
    },
    Signed {
        signed: Signed,
        proof: &'a [u8],
        action: Action,
    },
    Execute,
    CosignerCancel,
}

struct Reader<'a> {
    d: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProgramError> {
        if self.d.len() < n {
            return Err(ProgramError::InvalidInstructionData);
        }
        let (a, b) = self.d.split_at(n);
        self.d = b;
        Ok(a)
    }
    fn arr32(&mut self) -> Result<[u8; 32], ProgramError> {
        Ok(self.take(32)?.try_into().unwrap())
    }
    fn u8(&mut self) -> Result<u8, ProgramError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, ProgramError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, ProgramError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

impl<'a> GuardInstruction<'a> {
    pub fn unpack(data: &'a [u8]) -> Result<Self, ProgramError> {
        let mut r = Reader { d: data };
        let ix = match r.u8()? {
            IX_INIT => {
                let (cluster, first_root, pub_seed, delay_seconds) =
                    (r.arr32()?, r.arr32()?, r.arr32()?, r.i64()?);
                let cosigner = match (r.u8()?, r.arr32()?) {
                    (0, k) if k == [0u8; 32] => None,
                    (1, k) => Some(k),
                    _ => return Err(ProgramError::InvalidInstructionData),
                };
                GuardInstruction::Init {
                    cluster,
                    first_root,
                    pub_seed,
                    delay_seconds,
                    cosigner,
                }
            }
            IX_SIGNED => {
                let signed = Signed {
                    leaf: r.u32()?,
                    expires_at: r.i64()?,
                };
                let proof = r.take(PROOF_BYTES)?;
                let action = match r.u8()? {
                    ACTION_PROPOSE_UPGRADE => Action::ProposeUpgrade {
                        buffer: r.arr32()?,
                        code_hash: r.arr32()?,
                        spill: r.arr32()?,
                    },
                    ACTION_PROPOSE_SET_AUTHORITY => Action::ProposeSetAuthority {
                        new_authority: r.arr32()?,
                    },
                    ACTION_CANCEL => Action::Cancel,
                    ACTION_ROTATE => Action::Rotate {
                        new_root: r.arr32()?,
                    },
                    _ => return Err(ProgramError::InvalidInstructionData),
                };
                GuardInstruction::Signed {
                    signed,
                    proof,
                    action,
                }
            }
            IX_EXECUTE => GuardInstruction::Execute,
            IX_COSIGNER_CANCEL => GuardInstruction::CosignerCancel,
            _ => return Err(ProgramError::InvalidInstructionData),
        };
        if !r.d.is_empty() {
            return Err(ProgramError::InvalidInstructionData);
        }
        Ok(ix)
    }
}

// ---- data and instruction builders (clients, tools, tests) ----

pub fn init_data(
    cluster: &[u8; 32],
    first_root: &[u8; 32],
    pub_seed: &[u8; 32],
    delay_seconds: i64,
    cosigner: Option<&[u8; 32]>,
) -> Vec<u8> {
    let mut d = vec![IX_INIT];
    d.extend_from_slice(cluster);
    d.extend_from_slice(first_root);
    d.extend_from_slice(pub_seed);
    d.extend_from_slice(&delay_seconds.to_le_bytes());
    match cosigner {
        Some(k) => {
            d.push(1);
            d.extend_from_slice(k);
        }
        None => d.extend_from_slice(&[0u8; 33]),
    }
    d
}

pub fn signed_data(signed: &Signed, proof: &[u8], action: &Action) -> Vec<u8> {
    let mut d = vec![IX_SIGNED];
    d.extend_from_slice(&signed.leaf.to_le_bytes());
    d.extend_from_slice(&signed.expires_at.to_le_bytes());
    d.extend_from_slice(proof);
    d.push(action.tag());
    let mut p = [0u8; 96];
    let n = action.payload(&mut p);
    d.extend_from_slice(&p[..n]);
    d
}

pub fn init(
    program_id: &Pubkey,
    guard: &Pubkey,
    payer: &Pubkey,
    target: &Pubkey,
    programdata: &Pubkey,
    data: Vec<u8>,
) -> Instruction {
    Instruction {
        program_id: *program_id,
        accounts: vec![
            AccountMeta::new(*guard, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*target, false),
            AccountMeta::new_readonly(*programdata, false),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
        data,
    }
}

pub fn signed(
    program_id: &Pubkey,
    guard: &Pubkey,
    relayer: &Pubkey,
    buffer: Option<&Pubkey>,
    data: Vec<u8>,
) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new(*guard, false),
        AccountMeta::new_readonly(*relayer, true),
    ];
    if let Some(b) = buffer {
        accounts.push(AccountMeta::new_readonly(*b, false));
    }
    Instruction {
        program_id: *program_id,
        accounts,
        data,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn execute(
    program_id: &Pubkey,
    guard: &Pubkey,
    programdata: &Pubkey,
    target: &Pubkey,
    buffer_or_new_authority: &Pubkey,
    spill: &Pubkey,
    cosigner: Option<&Pubkey>,
) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new(*guard, false),
        AccountMeta::new(*programdata, false),
        AccountMeta::new(*target, false),
        AccountMeta::new(*buffer_or_new_authority, false),
        AccountMeta::new(*spill, false),
        AccountMeta::new_readonly(sysvar::rent::ID, false),
        AccountMeta::new_readonly(sysvar::clock::ID, false),
        AccountMeta::new_readonly(LOADER_ID, false),
    ];
    if let Some(c) = cosigner {
        accounts.push(AccountMeta::new_readonly(*c, true));
    }
    Instruction {
        program_id: *program_id,
        accounts,
        data: vec![IX_EXECUTE],
    }
}

pub fn cosigner_cancel(program_id: &Pubkey, guard: &Pubkey, cosigner: &Pubkey) -> Instruction {
    Instruction {
        program_id: *program_id,
        accounts: vec![
            AccountMeta::new(*guard, false),
            AccountMeta::new_readonly(*cosigner, true),
        ],
        data: vec![IX_COSIGNER_CANCEL],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let d = init_data(&[1; 32], &[2; 32], &[3; 32], 3600, Some(&[4; 32]));
        assert_eq!(
            GuardInstruction::unpack(&d).unwrap(),
            GuardInstruction::Init {
                cluster: [1; 32],
                first_root: [2; 32],
                pub_seed: [3; 32],
                delay_seconds: 3600,
                cosigner: Some([4; 32])
            }
        );
        let proof = vec![7u8; PROOF_BYTES];
        let a = Action::ProposeUpgrade {
            buffer: [1; 32],
            code_hash: [2; 32],
            spill: [3; 32],
        };
        let s = Signed {
            leaf: 5,
            expires_at: 99,
        };
        let d = signed_data(&s, &proof, &a);
        assert_eq!(
            GuardInstruction::unpack(&d).unwrap(),
            GuardInstruction::Signed {
                signed: s,
                proof: &proof,
                action: a
            }
        );
        let mut long = d.clone();
        long.push(0);
        assert!(GuardInstruction::unpack(&long).is_err());
        assert!(GuardInstruction::unpack(&d[..d.len() - 1]).is_err());
        assert!(GuardInstruction::unpack(&[9]).is_err());
        assert!(GuardInstruction::unpack(&[]).is_err());
        // has_cosigner 0 with a non-zero key is refused
        let mut bad = init_data(&[1; 32], &[2; 32], &[3; 32], 3600, None);
        let n = bad.len();
        bad[n - 1] = 1;
        assert!(GuardInstruction::unpack(&bad).is_err());
    }
}
