//! The upgrade target of the end-to-end test: it only logs which version it is.
#![forbid(unsafe_code)]

use solana_program::{account_info::AccountInfo, entrypoint::ProgramResult, msg, pubkey::Pubkey};

#[cfg(not(feature = "v2"))]
pub const VERSION: &str = "sample v1";
#[cfg(feature = "v2")]
pub const VERSION: &str = "sample v2";

#[cfg(not(feature = "no-entrypoint"))]
solana_program::entrypoint!(process);

pub fn process(_program_id: &Pubkey, _accounts: &[AccountInfo], _data: &[u8]) -> ProgramResult {
    msg!(VERSION);
    Ok(())
}
