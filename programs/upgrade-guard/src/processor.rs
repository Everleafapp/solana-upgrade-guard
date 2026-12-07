//! Instruction handlers.

use crate::digest::{digest, Action, Signed};
use crate::error::GuardError;
use crate::instruction::GuardInstruction;
use crate::loader::{self, LOADER_ID};
use crate::state::{
    guard_id, GuardState, Pending, GUARD_SEED, GUARD_SIZE, MAX_DELAY_SECONDS, PENDING_NONE,
    PENDING_SET_AUTHORITY, PENDING_UPGRADE, RESERVED_START,
};
use leaf_wots::hash::keccak;
use leaf_wots::{verify, LEAVES};
use solana_program::{
    account_info::{next_account_info, AccountInfo},
    entrypoint::ProgramResult,
    msg,
    program::invoke_signed,
    program_error::ProgramError,
    pubkey::Pubkey,
    sysvar::{clock::Clock, rent::Rent, Sysvar},
};
use solana_system_interface::{instruction as system_instruction, program as system_program};

pub fn process(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    match GuardInstruction::unpack(data)? {
        GuardInstruction::Init {
            cluster,
            first_root,
            pub_seed,
            delay_seconds,
            cosigner,
        } => init(
            program_id,
            accounts,
            cluster,
            first_root,
            pub_seed,
            delay_seconds,
            cosigner,
        ),
        GuardInstruction::Signed {
            signed,
            proof,
            action,
        } => signed_action(program_id, accounts, signed, proof, action),
        GuardInstruction::Execute => execute(program_id, accounts),
        GuardInstruction::CosignerCancel => cosigner_cancel(program_id, accounts),
    }
}

/// Create the guard for a target program whose upgrade authority is already the guard PDA (set it with the loader's
/// SetAuthority earlier in the same transaction). Anyone may call; every parameter is in the guard's address.
fn init(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    cluster: [u8; 32],
    first_root: [u8; 32],
    pub_seed: [u8; 32],
    delay_seconds: i64,
    cosigner: Option<[u8; 32]>,
) -> ProgramResult {
    let it = &mut accounts.iter();
    let guard = next_account_info(it)?;
    let payer = next_account_info(it)?;
    let target = next_account_info(it)?;
    let programdata = next_account_info(it)?;
    let system = next_account_info(it)?;
    if !payer.is_signer || !payer.is_writable || !guard.is_writable {
        return Err(ProgramError::MissingRequiredSignature);
    }
    if *system.key != system_program::ID {
        return Err(ProgramError::IncorrectProgramId);
    }
    if first_root == [0u8; 32] {
        return Err(GuardError::ZeroRoot.into());
    }
    if !(0..=MAX_DELAY_SECONDS).contains(&delay_seconds) {
        return Err(GuardError::InvalidDelay.into());
    }
    check_target(target, programdata)?;
    let id = guard_id(
        &cluster,
        &target.key.to_bytes(),
        &first_root,
        &pub_seed,
        delay_seconds,
        cosigner.as_ref(),
    );
    let (pda, bump) = Pubkey::find_program_address(&[GUARD_SEED, &id], program_id);
    if *guard.key != pda {
        return Err(GuardError::InvalidGuard.into());
    }
    if guard.owner == program_id {
        return Err(GuardError::AlreadyInitialized.into());
    }
    if loader::programdata_authority(&programdata.try_borrow_data()?) != Some(Some(pda)) {
        return Err(GuardError::NotTheAuthority.into());
    }
    create_pda(
        program_id,
        payer,
        guard,
        system,
        GUARD_SIZE,
        &[GUARD_SEED, &id, &[bump]],
    )?;
    let state = GuardState {
        bump,
        guard_id: id,
        cluster,
        target: target.key.to_bytes(),
        root: first_root,
        pub_seed,
        epoch: 0,
        next_leaf: 0,
        next_reserved: RESERVED_START,
        delay_seconds,
        cosigner,
        pending: Pending::default(),
    };
    state.pack(&mut guard.try_borrow_mut_data()?)
}

/// A signed action: propose an upgrade or authority change, cancel, or rotate to a new tree.
fn signed_action(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    signed: Signed,
    proof: &[u8],
    action: Action,
) -> ProgramResult {
    let it = &mut accounts.iter();
    let guard = next_account_info(it)?;
    let relayer = next_account_info(it)?;
    if !relayer.is_signer {
        return Err(ProgramError::MissingRequiredSignature);
    }
    let mut state = load_guard(program_id, guard)?;
    let now = Clock::get()?.unix_timestamp;
    if now > signed.expires_at {
        return Err(GuardError::Expired.into());
    }
    let leaf = signed.leaf;
    if leaf >= LEAVES {
        return Err(GuardError::LeafOutOfRange.into());
    }
    let reserved = leaf >= RESERVED_START;
    if reserved && !action.is_management() {
        return Err(GuardError::ReservedLeafAction.into());
    }
    if leaf
        < if reserved {
            state.next_reserved
        } else {
            state.next_leaf
        }
    {
        return Err(GuardError::LeafUsed.into());
    }
    let d = digest(
        &state.cluster,
        &program_id.to_bytes(),
        &guard.key.to_bytes(),
        &state.target,
        state.epoch,
        &signed,
        &action,
    );
    if !verify(
        proof,
        &d,
        &state.root,
        &state.pub_seed,
        0,
        state.epoch,
        leaf,
    ) {
        return Err(GuardError::BadSignature.into());
    }
    if reserved {
        state.next_reserved = leaf + 1;
    } else {
        state.next_leaf = leaf + 1;
    }

    let ready_at = now.saturating_add(state.delay_seconds);
    match action {
        Action::ProposeUpgrade {
            buffer,
            code_hash,
            spill,
        } => {
            let buf = next_account_info(it)?;
            if buf.key.to_bytes() != buffer {
                return Err(GuardError::PendingMismatch.into());
            }
            check_buffer(buf, guard.key, &code_hash)?;
            state.pending = Pending {
                kind: PENDING_UPGRADE,
                account: buffer,
                code_hash,
                spill,
                ready_at,
                leaf,
            };
            msg!("upgrade proposed, ready at {}", ready_at);
        }
        Action::ProposeSetAuthority { new_authority } => {
            state.pending = Pending {
                kind: PENDING_SET_AUTHORITY,
                account: new_authority,
                code_hash: [0; 32],
                spill: [0; 32],
                ready_at,
                leaf,
            };
            msg!("authority change proposed, ready at {}", ready_at);
        }
        Action::Cancel => {
            if !state.clear_pending() {
                return Err(GuardError::NothingPending.into());
            }
            msg!("pending action cancelled");
        }
        Action::Rotate { new_root } => {
            if new_root == [0u8; 32] {
                return Err(GuardError::ZeroRoot.into());
            }
            state.rotate(new_root);
            msg!("rotated to epoch {}", state.epoch);
        }
    }
    state.pack(&mut guard.try_borrow_mut_data()?)
}

/// Carry out the pending action once its delay has passed. Anyone may call, unless the guard has a co-signer, which
/// must then sign.
fn execute(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let guard = next_account_info(it)?;
    let programdata = next_account_info(it)?;
    let target = next_account_info(it)?;
    let item = next_account_info(it)?;
    let spill = next_account_info(it)?;
    let rent = next_account_info(it)?;
    let clock = next_account_info(it)?;
    let loader_program = next_account_info(it)?;
    let mut state = load_guard(program_id, guard)?;
    if state.pending.kind == PENDING_NONE {
        return Err(GuardError::NothingPending.into());
    }
    if Clock::get()?.unix_timestamp < state.pending.ready_at {
        return Err(GuardError::NotReady.into());
    }
    if let Some(c) = state.cosigner {
        let cosigner = next_account_info(it)?;
        if cosigner.key.to_bytes() != c || !cosigner.is_signer {
            return Err(GuardError::MissingCosigner.into());
        }
    }
    if target.key.to_bytes() != state.target || *loader_program.key != LOADER_ID {
        return Err(GuardError::InvalidTarget.into());
    }
    check_target(target, programdata)?;
    let seeds: &[&[u8]] = &[GUARD_SEED, &state.guard_id, &[state.bump]];
    let pending = core::mem::take(&mut state.pending);
    if pending.kind == PENDING_UPGRADE {
        if item.key.to_bytes() != pending.account || spill.key.to_bytes() != pending.spill {
            return Err(GuardError::PendingMismatch.into());
        }
        // The buffer's authority is the guard, so nobody else could have written to it; check again anyway.
        check_buffer(item, guard.key, &pending.code_hash)?;
        let ix = loader::upgrade(programdata.key, target.key, item.key, spill.key, guard.key);
        invoke_signed(
            &ix,
            &[
                programdata.clone(),
                target.clone(),
                item.clone(),
                spill.clone(),
                rent.clone(),
                clock.clone(),
                guard.clone(),
            ],
            &[seeds],
        )?;
        msg!("upgraded");
    } else if pending.kind == PENDING_SET_AUTHORITY {
        if pending.account == [0u8; 32] {
            let ix = loader::set_authority(programdata.key, guard.key, None);
            invoke_signed(&ix, &[programdata.clone(), guard.clone()], &[seeds])?;
            msg!("program made immutable");
        } else {
            if item.key.to_bytes() != pending.account {
                return Err(GuardError::PendingMismatch.into());
            }
            let ix = loader::set_authority(programdata.key, guard.key, Some(item.key));
            invoke_signed(
                &ix,
                &[programdata.clone(), guard.clone(), item.clone()],
                &[seeds],
            )?;
            msg!("upgrade authority handed over");
        }
    } else {
        return Err(ProgramError::InvalidAccountData);
    }
    state.pack(&mut guard.try_borrow_mut_data()?)
}

/// The co-signer may cancel a pending action on its own: a veto, never a way to act.
fn cosigner_cancel(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let guard = next_account_info(it)?;
    let cosigner = next_account_info(it)?;
    let mut state = load_guard(program_id, guard)?;
    match state.cosigner {
        Some(c) if c == cosigner.key.to_bytes() && cosigner.is_signer => {}
        _ => return Err(GuardError::MissingCosigner.into()),
    }
    if !state.clear_pending() {
        return Err(GuardError::NothingPending.into());
    }
    msg!("pending action cancelled by the co-signer");
    state.pack(&mut guard.try_borrow_mut_data()?)
}

/// The target is an upgradeable program and `programdata` is its program-data account.
fn check_target(target: &AccountInfo, programdata: &AccountInfo) -> ProgramResult {
    if *target.owner != LOADER_ID || *programdata.owner != LOADER_ID {
        return Err(GuardError::InvalidTarget.into());
    }
    if loader::program_data_of(&target.try_borrow_data()?) != Some(*programdata.key) {
        return Err(GuardError::InvalidTarget.into());
    }
    Ok(())
}

/// A loader buffer whose authority is the guard and whose contents hash to `code_hash`.
fn check_buffer(buffer: &AccountInfo, guard: &Pubkey, code_hash: &[u8; 32]) -> ProgramResult {
    if *buffer.owner != LOADER_ID {
        return Err(GuardError::InvalidBuffer.into());
    }
    let data = buffer.try_borrow_data()?;
    if loader::buffer_authority(&data) != Some(Some(*guard)) || data.len() <= loader::BUFFER_HEADER
    {
        return Err(GuardError::InvalidBuffer.into());
    }
    if keccak(&[&data[loader::BUFFER_HEADER..]]) != *code_hash {
        return Err(GuardError::CodeHashMismatch.into());
    }
    Ok(())
}

/// The guard account, checked: owned by this program, a guard, at its own PDA.
fn load_guard(program_id: &Pubkey, guard: &AccountInfo) -> Result<GuardState, ProgramError> {
    if guard.owner != program_id || !guard.is_writable {
        return Err(GuardError::InvalidGuard.into());
    }
    let state =
        GuardState::unpack(&guard.try_borrow_data()?).map_err(|_| GuardError::InvalidGuard)?;
    let pda =
        Pubkey::create_program_address(&[GUARD_SEED, &state.guard_id, &[state.bump]], program_id)
            .map_err(|_| GuardError::InvalidGuard)?;
    if pda != *guard.key {
        return Err(GuardError::InvalidGuard.into());
    }
    Ok(state)
}

/// Create a program-owned PDA of `size` bytes, coping with an address that already holds lamports.
fn create_pda<'a>(
    program_id: &Pubkey,
    payer: &AccountInfo<'a>,
    target: &AccountInfo<'a>,
    system: &AccountInfo<'a>,
    size: usize,
    seeds: &[&[u8]],
) -> ProgramResult {
    let rent = Rent::get()?.minimum_balance(size);
    let have = target.lamports();
    if have == 0 {
        let ix = system_instruction::create_account(
            payer.key,
            target.key,
            rent,
            size as u64,
            program_id,
        );
        return invoke_signed(
            &ix,
            &[payer.clone(), target.clone(), system.clone()],
            &[seeds],
        );
    }
    if *target.owner != system_program::ID || !target.data_is_empty() {
        return Err(ProgramError::AccountAlreadyInitialized);
    }
    if have < rent {
        let ix = system_instruction::transfer(payer.key, target.key, rent - have);
        solana_program::program::invoke(&ix, &[payer.clone(), target.clone(), system.clone()])?;
    }
    invoke_signed(
        &system_instruction::allocate(target.key, size as u64),
        &[target.clone(), system.clone()],
        &[seeds],
    )?;
    invoke_signed(
        &system_instruction::assign(target.key, program_id),
        &[target.clone(), system.clone()],
        &[seeds],
    )
}
