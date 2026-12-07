//! The parts of the upgradeable BPF loader (loader v3) the guard reads and calls. Layouts are bincode, as the loader
//! writes them:
//!
//!   Program      u32 2 | programdata address (32)                                      36 bytes
//!   ProgramData  u32 3 | slot u64 | Option<authority>: u8 0/1 + (32)                   45-byte header, then the ELF
//!   Buffer       u32 1 | Option<authority>: u8 0/1 + (32)                              37-byte header, then the ELF
//!
//! Instructions are a u32 tag: Upgrade = 3 (programdata w, program w, buffer w, spill w, rent, clock, authority s),
//! SetAuthority = 4 (account w, current authority s, [new authority]).

use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey,
    pubkey::Pubkey,
    sysvar,
};

pub const LOADER_ID: Pubkey = pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");

pub const BUFFER_HEADER: usize = 37;
pub const PROGRAMDATA_HEADER: usize = 45;

const TAG_BUFFER: u32 = 1;
const TAG_PROGRAM: u32 = 2;
const TAG_PROGRAMDATA: u32 = 3;

fn tag(d: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?))
}

fn option_key(d: &[u8], at: usize) -> Option<Option<Pubkey>> {
    match *d.get(at)? {
        0 => Some(None),
        1 => Some(Some(Pubkey::new_from_array(
            d.get(at + 1..at + 33)?.try_into().ok()?,
        ))),
        _ => None,
    }
}

/// The program-data address a Program account points to.
pub fn program_data_of(program_data: &[u8]) -> Option<Pubkey> {
    if tag(program_data)? != TAG_PROGRAM {
        return None;
    }
    Some(Pubkey::new_from_array(
        program_data.get(4..36)?.try_into().ok()?,
    ))
}

/// The upgrade authority stored in a ProgramData account (None: immutable).
pub fn programdata_authority(d: &[u8]) -> Option<Option<Pubkey>> {
    if tag(d)? != TAG_PROGRAMDATA {
        return None;
    }
    option_key(d, 12)
}

/// The authority stored in a Buffer account.
pub fn buffer_authority(d: &[u8]) -> Option<Option<Pubkey>> {
    if tag(d)? != TAG_BUFFER {
        return None;
    }
    option_key(d, 4)
}

/// The program-data PDA of a program.
pub fn programdata_address(program: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[program.as_ref()], &LOADER_ID).0
}

pub fn upgrade(
    programdata: &Pubkey,
    program: &Pubkey,
    buffer: &Pubkey,
    spill: &Pubkey,
    authority: &Pubkey,
) -> Instruction {
    Instruction {
        program_id: LOADER_ID,
        accounts: vec![
            AccountMeta::new(*programdata, false),
            AccountMeta::new(*program, false),
            AccountMeta::new(*buffer, false),
            AccountMeta::new(*spill, false),
            AccountMeta::new_readonly(sysvar::rent::ID, false),
            AccountMeta::new_readonly(sysvar::clock::ID, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data: 3u32.to_le_bytes().to_vec(),
    }
}

/// SetAuthority on a program-data account; `new = None` makes the program immutable.
pub fn set_authority(programdata: &Pubkey, current: &Pubkey, new: Option<&Pubkey>) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new(*programdata, false),
        AccountMeta::new_readonly(*current, true),
    ];
    if let Some(n) = new {
        accounts.push(AccountMeta::new_readonly(*n, false));
    }
    Instruction {
        program_id: LOADER_ID,
        accounts,
        data: 4u32.to_le_bytes().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loader_layouts() {
        let k = Pubkey::new_from_array([7; 32]);
        let mut pd = vec![3, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 1];
        pd.extend_from_slice(k.as_ref());
        assert_eq!(pd.len(), PROGRAMDATA_HEADER);
        assert_eq!(programdata_authority(&pd), Some(Some(k)));
        pd[12] = 0;
        assert_eq!(programdata_authority(&pd), Some(None));
        let mut b = vec![1, 0, 0, 0, 1];
        b.extend_from_slice(k.as_ref());
        assert_eq!(b.len(), BUFFER_HEADER);
        assert_eq!(buffer_authority(&b), Some(Some(k)));
        assert_eq!(programdata_authority(&b), None);
        let mut p = vec![2, 0, 0, 0];
        p.extend_from_slice(k.as_ref());
        assert_eq!(program_data_of(&p), Some(k));
        assert_eq!(program_data_of(&b), None);
    }
}
