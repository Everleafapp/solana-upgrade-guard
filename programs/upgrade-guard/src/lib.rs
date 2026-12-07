//! Upgrade Guard: a Solana program that holds another program's upgrade authority in a PDA. Every upgrade or
//! authority change needs a WOTS+ one-time signature (keccak256, w = 16, from the `leaf-wots` crate), waits out a
//! public delay, can be cancelled in the meantime, and can require a co-signer such as a Squads vault. See
//! docs/DESIGN.md.
#![forbid(unsafe_code)]

pub mod digest;
pub mod error;
pub mod instruction;
pub mod loader;
pub mod processor;
#[cfg(not(target_os = "solana"))]
pub mod signer;
pub mod state;

pub use leaf_wots;

#[cfg(not(feature = "no-entrypoint"))]
mod entrypoint {
    use solana_program::{
        account_info::AccountInfo, entrypoint, entrypoint::ProgramResult, pubkey::Pubkey,
    };

    entrypoint!(process_instruction);

    fn process_instruction(
        program_id: &Pubkey,
        accounts: &[AccountInfo],
        data: &[u8],
    ) -> ProgramResult {
        crate::processor::process(program_id, accounts, data)
    }
}
