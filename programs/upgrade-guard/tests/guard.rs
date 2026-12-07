//! Program tests on litesvm with the built programs (`cargo build-sbf` first): a sample program whose upgrade
//! authority is a guard, upgraded, cancelled, vetoed, handed over and made immutable through it.
#![allow(clippy::result_large_err)]

use std::sync::OnceLock;

use litesvm::types::{FailedTransactionMetadata, TransactionMetadata};
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_instruction::{error::InstructionError, Instruction};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;
use upgrade_guard::digest::{digest, Action, Signed};
use upgrade_guard::error::GuardError;
use upgrade_guard::instruction;
use upgrade_guard::loader::{self, LOADER_ID};
use upgrade_guard::signer::{pub_seed_of, tree_key, Tree};
use upgrade_guard::state::{
    guard_id, GuardState, GUARD_SEED, PENDING_NONE, PENDING_UPGRADE, RESERVED_START,
};

const CLUSTER: [u8; 32] = [0xc1; 32];
const NOW: i64 = 1_800_000_000;
const DELAY: i64 = 86_400;
const SEED: [u8; 32] = [0x5e; 32];

fn deploy(name: &str) -> Vec<u8> {
    let p = format!("{}/../../target/deploy/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&p)
        .unwrap_or_else(|e| panic!("read {p}: {e} (run the build script first, see README)"))
}
fn v1() -> &'static [u8] {
    static B: OnceLock<Vec<u8>> = OnceLock::new();
    B.get_or_init(|| deploy("guard_sample.so"))
}
fn v2() -> &'static [u8] {
    static B: OnceLock<Vec<u8>> = OnceLock::new();
    B.get_or_init(|| deploy("guard_sample_v2.so"))
}
fn tree(epoch: u32) -> &'static Tree {
    static T0: OnceLock<Tree> = OnceLock::new();
    static T1: OnceLock<Tree> = OnceLock::new();
    match epoch {
        0 => T0.get_or_init(|| tree_key(SEED, 0).build()),
        _ => T1.get_or_init(|| tree_key(SEED, 1).build()),
    }
}

struct Env {
    svm: LiteSVM,
    program: Address,
    target: Address,
    programdata: Address,
    guard: Address,
    payer: Keypair,
    cosigner: Option<Keypair>,
}

impl Env {
    /// A guard program, a sample target whose authority is already the guard PDA, and the guard initialised.
    fn new(cosigned: bool) -> Self {
        let mut svm = LiteSVM::new();
        let program = Address::new_unique();
        svm.add_program(program, &deploy("upgrade_guard.so"))
            .unwrap();
        let target = Address::new_unique();
        svm.add_program(target, v1()).unwrap();
        let programdata = loader::programdata_address(&target);
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 100_000_000_000).unwrap();
        let cosigner = cosigned.then(Keypair::new);
        let mut env = Env {
            svm,
            program,
            target,
            programdata,
            guard: Address::default(),
            payer,
            cosigner,
        };
        env.set_time(NOW);
        env.guard = env.guard_address(&tree(0).root(), DELAY);
        env.set_target_authority(Some(env.guard));
        let ix = env.init_ix(&tree(0).root(), DELAY);
        env.send(&[ix]).unwrap();
        env
    }

    fn cosigner_key(&self) -> Option<[u8; 32]> {
        self.cosigner.as_ref().map(|k| k.pubkey().to_bytes())
    }

    fn guard_address(&self, root: &[u8; 32], delay: i64) -> Address {
        let id = guard_id(
            &CLUSTER,
            &self.target.to_bytes(),
            root,
            &pub_seed_of(&SEED),
            delay,
            self.cosigner_key().as_ref(),
        );
        Address::find_program_address(&[GUARD_SEED, &id], &self.program).0
    }

    fn init_ix(&self, root: &[u8; 32], delay: i64) -> Instruction {
        let guard = self.guard_address(root, delay);
        let data = instruction::init_data(
            &CLUSTER,
            root,
            &pub_seed_of(&SEED),
            delay,
            self.cosigner_key().as_ref(),
        );
        instruction::init(
            &self.program,
            &guard,
            &self.payer.pubkey(),
            &self.target,
            &self.programdata,
            data,
        )
    }

    /// Rewrite the target's program-data authority (as the loader's SetAuthority would).
    fn set_target_authority(&mut self, a: Option<Address>) {
        let mut acc = self.svm.get_account(&self.programdata).unwrap();
        match a {
            Some(k) => {
                acc.data[12] = 1;
                acc.data[13..45].copy_from_slice(k.as_ref());
            }
            None => acc.data[12..45].fill(0),
        }
        self.svm.set_account(self.programdata, acc).unwrap();
    }

    fn set_time(&mut self, t: i64) {
        let mut c: solana_clock::Clock = self.svm.get_sysvar();
        c.unix_timestamp = t;
        self.svm.set_sysvar(&c);
    }

    fn advance(&mut self, secs: i64) {
        let mut c: solana_clock::Clock = self.svm.get_sysvar();
        c.unix_timestamp += secs;
        let slot = c.slot + 10;
        self.svm.warp_to_slot(slot);
        c.slot = slot;
        self.svm.set_sysvar(&c);
    }

    fn state(&self) -> GuardState {
        GuardState::unpack(&self.svm.get_account(&self.guard).unwrap().data).unwrap()
    }

    /// A loader buffer holding `elf`, with the given authority.
    fn buffer(&mut self, elf: &[u8], authority: &Address) -> Address {
        let b = Address::new_unique();
        let mut data = vec![1, 0, 0, 0, 1];
        data.extend_from_slice(authority.as_ref());
        data.extend_from_slice(elf);
        let lamports = self.svm.minimum_balance_for_rent_exemption(data.len());
        self.svm
            .set_account(
                b,
                Account {
                    lamports,
                    data,
                    owner: LOADER_ID,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
        b
    }

    fn signed_ix(&self, leaf: u32, action: Action, buffer: Option<&Address>) -> Instruction {
        let s = self.state();
        let signed = Signed {
            leaf,
            expires_at: NOW + 30 * DELAY,
        };
        let d = digest(
            &CLUSTER,
            &self.program.to_bytes(),
            &self.guard.to_bytes(),
            &self.target.to_bytes(),
            s.epoch,
            &signed,
            &action,
        );
        let proof = tree(s.epoch).prove(leaf, &d);
        instruction::signed(
            &self.program,
            &self.guard,
            &self.payer.pubkey(),
            buffer,
            instruction::signed_data(&signed, &proof, &action),
        )
    }

    fn propose_upgrade(&self, leaf: u32, buffer: &Address, elf: &[u8]) -> Instruction {
        let action = Action::ProposeUpgrade {
            buffer: buffer.to_bytes(),
            code_hash: upgrade_guard::leaf_wots::hash::keccak(&[elf]),
            spill: self.payer.pubkey().to_bytes(),
        };
        self.signed_ix(leaf, action, Some(buffer))
    }

    fn execute_ix(&self, item: &Address) -> Instruction {
        let c = self.cosigner.as_ref().map(|k| k.pubkey());
        instruction::execute(
            &self.program,
            &self.guard,
            &self.programdata,
            &self.target,
            item,
            &self.payer.pubkey(),
            c.as_ref(),
        )
    }

    fn send(
        &mut self,
        ixs: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.send_with(ixs, &[])
    }

    fn send_with(
        &mut self,
        ixs: &[Instruction],
        extra: &[&Keypair],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let mut signers: Vec<&Keypair> = vec![&self.payer];
        signers.extend_from_slice(extra);
        let tx = Transaction::new_signed_with_payer(
            ixs,
            Some(&self.payer.pubkey()),
            &signers,
            self.svm.latest_blockhash(),
        );
        let r = self.svm.send_transaction(tx);
        self.svm.expire_blockhash();
        r
    }

    /// Invoke the target and return its log line.
    fn sample_says(&mut self) -> String {
        let ix = Instruction {
            program_id: self.target,
            accounts: vec![],
            data: vec![],
        };
        let m = self.send(&[ix]).unwrap();
        m.logs
            .iter()
            .find(|l| l.contains("sample v"))
            .cloned()
            .unwrap_or_default()
    }

    fn authority(&self) -> Option<Option<Address>> {
        loader::programdata_authority(&self.svm.get_account(&self.programdata).unwrap().data)
    }
}

fn custom(r: Result<TransactionMetadata, FailedTransactionMetadata>) -> u32 {
    match r {
        Err(f) => match f.err {
            TransactionError::InstructionError(_, InstructionError::Custom(c)) => c,
            e => panic!("expected a custom error, got {e:?}\n{:?}", f.meta.logs),
        },
        Ok(_) => panic!("expected failure"),
    }
}

fn err(e: GuardError) -> u32 {
    e as u32
}

#[test]
fn upgrade_after_the_delay() {
    let mut env = Env::new(false);
    assert!(env.sample_says().contains("sample v1"));
    let buf = env.buffer(v2(), &env.guard.clone());
    let ix = env.propose_upgrade(0, &buf, v2());
    env.send(&[ix]).unwrap();
    let s = env.state();
    assert_eq!(s.pending.kind, PENDING_UPGRADE);
    assert_eq!(s.pending.ready_at, NOW + DELAY);
    assert_eq!(s.next_leaf, 1);

    // Too early.
    let ix = env.execute_ix(&buf);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::NotReady));
    env.advance(DELAY);
    let ix = env.execute_ix(&buf);
    env.send(&[ix]).unwrap();
    assert_eq!(env.state().pending.kind, PENDING_NONE);
    env.advance(1);
    assert!(env.sample_says().contains("sample v2"));
    // The guard is still the authority, and a second execute has nothing to do.
    assert_eq!(env.authority(), Some(Some(env.guard)));
    let ix = env.execute_ix(&buf);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::NothingPending));
}

#[test]
fn replayed_tampered_and_reserved_leaves_are_refused() {
    let mut env = Env::new(false);
    let buf = env.buffer(v2(), &env.guard.clone());
    let ix = env.propose_upgrade(3, &buf, v2());
    env.send(std::slice::from_ref(&ix)).unwrap();
    // Same leaf again, and a lower one.
    assert_eq!(custom(env.send(&[ix])), err(GuardError::LeafUsed));
    let ix = env.propose_upgrade(2, &buf, v2());
    assert_eq!(custom(env.send(&[ix])), err(GuardError::LeafUsed));
    // A flipped proof byte.
    let mut ix = env.propose_upgrade(4, &buf, v2());
    ix.data[100] ^= 1;
    assert_eq!(custom(env.send(&[ix])), err(GuardError::BadSignature));
    // A reserved leaf may cancel but not propose.
    let ix = env.propose_upgrade(RESERVED_START, &buf, v2());
    assert_eq!(custom(env.send(&[ix])), err(GuardError::ReservedLeafAction));
    let ix = env.signed_ix(RESERVED_START, Action::Cancel, None);
    env.send(&[ix]).unwrap();
    assert_eq!(env.state().next_reserved, RESERVED_START + 1);
    assert_eq!(env.state().next_leaf, 4);
}

#[test]
fn buffer_must_match_the_signed_hash_and_belong_to_the_guard() {
    let mut env = Env::new(false);
    // Signed hash of v2, buffer holds v1.
    let buf = env.buffer(v1(), &env.guard.clone());
    let ix = env.propose_upgrade(0, &buf, v2());
    assert_eq!(custom(env.send(&[ix])), err(GuardError::CodeHashMismatch));
    // Buffer whose authority is someone else (they could rewrite it before the upgrade).
    let other = Address::new_unique();
    let buf = env.buffer(v2(), &other);
    let ix = env.propose_upgrade(0, &buf, v2());
    assert_eq!(custom(env.send(&[ix])), err(GuardError::InvalidBuffer));
}

#[test]
fn execute_takes_only_the_signed_buffer_and_spill() {
    let mut env = Env::new(false);
    let buf = env.buffer(v2(), &env.guard.clone());
    let other = env.buffer(v2(), &env.guard.clone());
    let ix = env.propose_upgrade(0, &buf, v2());
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let ix = env.execute_ix(&other);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::PendingMismatch));
    let mut ix = env.execute_ix(&buf);
    ix.accounts[4].pubkey = Address::new_unique();
    assert_eq!(custom(env.send(&[ix])), err(GuardError::PendingMismatch));
}

#[test]
fn a_signed_cancel_stops_the_upgrade() {
    let mut env = Env::new(false);
    let buf = env.buffer(v2(), &env.guard.clone());
    let ix = env.propose_upgrade(0, &buf, v2());
    env.send(&[ix]).unwrap();
    let ix = env.signed_ix(1, Action::Cancel, None);
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let ix = env.execute_ix(&buf);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::NothingPending));
    let ix = env.signed_ix(2, Action::Cancel, None);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::NothingPending));
    env.advance(1);
    assert!(env.sample_says().contains("sample v1"));
}

#[test]
fn a_new_proposal_restarts_the_delay() {
    let mut env = Env::new(false);
    let buf = env.buffer(v2(), &env.guard.clone());
    let ix = env.propose_upgrade(0, &buf, v2());
    env.send(&[ix]).unwrap();
    env.advance(DELAY - 10);
    let ix = env.propose_upgrade(1, &buf, v2());
    env.send(&[ix]).unwrap();
    env.advance(20);
    let ix = env.execute_ix(&buf);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::NotReady));
}

#[test]
fn cosigner_must_sign_execute_and_may_veto() {
    let mut env = Env::new(true);
    let cos = env.cosigner.as_ref().unwrap().insecure_clone();
    let buf = env.buffer(v2(), &env.guard.clone());
    let ix = env.propose_upgrade(0, &buf, v2());
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    // Without the co-signer's signature.
    let mut ix = env.execute_ix(&buf);
    ix.accounts[8].is_signer = false;
    assert_eq!(custom(env.send(&[ix])), err(GuardError::MissingCosigner));
    // Missing entirely.
    let mut ix = env.execute_ix(&buf);
    ix.accounts.pop();
    assert!(env.send(&[ix]).is_err());
    // A stranger cannot veto; the co-signer can.
    let stranger = Keypair::new();
    let ix = instruction::cosigner_cancel(&env.program, &env.guard, &stranger.pubkey());
    assert_eq!(
        custom(env.send_with(&[ix], &[&stranger])),
        err(GuardError::MissingCosigner)
    );
    let ix = instruction::cosigner_cancel(&env.program, &env.guard, &cos.pubkey());
    env.send_with(&[ix], &[&cos]).unwrap();
    assert_eq!(env.state().pending.kind, PENDING_NONE);
    // Propose again and execute with the co-signer.
    let ix = env.propose_upgrade(1, &buf, v2());
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let ix = env.execute_ix(&buf);
    env.send_with(&[ix], &[&cos]).unwrap();
    env.advance(1);
    assert!(env.sample_says().contains("sample v2"));
}

#[test]
fn hand_over_and_make_immutable() {
    let mut env = Env::new(false);
    let next = Address::new_unique();
    let ix = env.signed_ix(
        0,
        Action::ProposeSetAuthority {
            new_authority: next.to_bytes(),
        },
        None,
    );
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let ix = env.execute_ix(&next);
    env.send(&[ix]).unwrap();
    assert_eq!(env.authority(), Some(Some(next)));

    let mut env = Env::new(false);
    let ix = env.signed_ix(
        0,
        Action::ProposeSetAuthority {
            new_authority: [0; 32],
        },
        None,
    );
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let ix = env.execute_ix(&Address::new_unique());
    env.send(&[ix]).unwrap();
    assert_eq!(env.authority(), Some(None));
}

#[test]
fn rotate_moves_to_a_new_tree_and_old_signatures_fail() {
    let mut env = Env::new(false);
    let buf = env.buffer(v2(), &env.guard.clone());
    let pending = env.propose_upgrade(0, &buf, v2());
    env.send(&[pending]).unwrap();
    let old = env.propose_upgrade(5, &buf, v2());
    let ix = env.signed_ix(
        1,
        Action::Rotate {
            new_root: tree(1).root(),
        },
        None,
    );
    env.send(&[ix]).unwrap();
    let s = env.state();
    assert_eq!((s.epoch, s.next_leaf, s.pending.kind), (1, 0, PENDING_NONE));
    // A signature made under epoch 0 no longer verifies.
    assert_eq!(custom(env.send(&[old])), err(GuardError::BadSignature));
    let ix = env.propose_upgrade(0, &buf, v2());
    env.send(&[ix]).unwrap();
}

#[test]
fn init_needs_the_authority_and_binds_the_tree() {
    let mut env = Env::new(false);
    // Already initialised.
    let ix = env.init_ix(&tree(0).root(), DELAY);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::AlreadyInitialized));
    // A guard for another tree is another address, whose authority the target does not name.
    let ix = env.init_ix(&tree(1).root(), DELAY);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::NotTheAuthority));
    // Someone passing the real guard address with their own tree fails on the address.
    let mut ix = env.init_ix(&tree(1).root(), DELAY);
    ix.accounts[0].pubkey = env.guard;
    assert_eq!(custom(env.send(&[ix])), err(GuardError::InvalidGuard));
    // Delay bounds.
    let ix = env.init_ix(&tree(0).root(), -1);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::InvalidDelay));
}

#[test]
fn expired_actions_are_refused() {
    let mut env = Env::new(false);
    let ix = env.signed_ix(0, Action::Cancel, None);
    env.set_time(NOW + 31 * DELAY);
    assert_eq!(custom(env.send(&[ix])), err(GuardError::Expired));
}
