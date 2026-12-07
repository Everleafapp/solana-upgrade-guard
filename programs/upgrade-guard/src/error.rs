//! Program errors, returned as `ProgramError::Custom(code)`. Codes are stable: clients match on them.

use solana_program::program_error::ProgramError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum GuardError {
    /// The guard account is not this program's guard PDA for its stored id, or not initialised.
    InvalidGuard = 0,
    /// Init: the guard already exists.
    AlreadyInitialized = 1,
    /// A root must not be zero.
    ZeroRoot = 2,
    /// The signed action's expiry has passed.
    Expired = 3,
    /// The leaf index is 4096 or more.
    LeafOutOfRange = 4,
    /// The leaf is below its region's counter: already used or skipped.
    LeafUsed = 5,
    /// The signature does not recover the stored root for this digest.
    BadSignature = 6,
    /// A reserved leaf (4080..4095) signed something other than Cancel or Rotate.
    ReservedLeafAction = 7,
    /// Execute or Cancel with nothing pending.
    NothingPending = 8,
    /// Execute before the delay has passed.
    NotReady = 9,
    /// The target's program or program-data account is not an upgradeable-loader account of that program.
    InvalidTarget = 10,
    /// Init: the target's upgrade authority is not this guard (set it in the same transaction first).
    NotTheAuthority = 11,
    /// The buffer is not an upgradeable-loader buffer whose authority is this guard.
    InvalidBuffer = 12,
    /// The buffer's contents do not hash to the signed code hash.
    CodeHashMismatch = 13,
    /// An account does not match the pending action (buffer, spill or new authority).
    PendingMismatch = 14,
    /// The guard has a co-signer and it did not sign.
    MissingCosigner = 15,
    /// Init: the delay is negative or above the maximum.
    InvalidDelay = 16,
}

impl From<GuardError> for ProgramError {
    fn from(e: GuardError) -> Self {
        ProgramError::Custom(e as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        assert_eq!(
            ProgramError::from(GuardError::InvalidGuard),
            ProgramError::Custom(0)
        );
        assert_eq!(
            ProgramError::from(GuardError::BadSignature),
            ProgramError::Custom(6)
        );
        assert_eq!(
            ProgramError::from(GuardError::InvalidDelay),
            ProgramError::Custom(16)
        );
    }
}
