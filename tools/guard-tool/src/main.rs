//! guard-tool: the off-chain side of the Upgrade Guard. It prints JSON; it never sends anything.
//!
//!   guard-tool keys          --seed-file F [--epoch N]
//!   guard-tool code-hash     --file program.so [--len BYTES]
//!   guard-tool init-data     --cluster HEX --root HEX --pub-seed HEX --delay SECONDS [--cosigner PUBKEY]
//!   guard-tool guard-address --program P --cluster HEX --target T --root HEX --pub-seed HEX --delay S [--cosigner K]
//!   guard-tool sign          --seed-file F --epoch N --leaf L --expires UNIX --program P --guard G --target T
//!                            --cluster HEX --action propose-upgrade|set-authority|cancel|rotate
//!                            [--buffer B --code-hash HEX --spill S] [--new-authority K|none] [--new-root HEX]
//!
//! The seed file holds the 32-byte secret as hex. Keep it offline. The tool does not track used leaves: the caller
//! must never sign two different actions with one leaf (the program refuses a leaf twice, but cannot see a signature
//! that was never submitted).

use std::collections::HashMap;
use std::str::FromStr;

use leaf_wots::hash::keccak;
use solana_program::pubkey::Pubkey;
use upgrade_guard::digest::{digest, Action, Signed};
use upgrade_guard::instruction::{init_data, signed_data};
use upgrade_guard::signer::{pub_seed_of, tree_key};
use upgrade_guard::state::{guard_id, GUARD_SEED};

type Args = HashMap<String, String>;

fn parse(args: &[String]) -> Result<Args, String> {
    let mut m = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let k = args[i]
            .strip_prefix("--")
            .ok_or_else(|| format!("unexpected argument {}", args[i]))?;
        let v = args
            .get(i + 1)
            .ok_or_else(|| format!("--{k} needs a value"))?;
        m.insert(k.to_string(), v.clone());
        i += 2;
    }
    Ok(m)
}

fn get<'a>(a: &'a Args, k: &str) -> Result<&'a str, String> {
    a.get(k)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("missing --{k}"))
}

fn hex32(s: &str) -> Result<[u8; 32], String> {
    let v = hex::decode(s.trim().trim_start_matches("0x")).map_err(|e| format!("bad hex: {e}"))?;
    v.try_into()
        .map_err(|_| "expected 32 bytes of hex".to_string())
}

fn key(s: &str) -> Result<Pubkey, String> {
    Pubkey::from_str(s).map_err(|e| format!("bad public key {s}: {e}"))
}

fn num<T: FromStr>(a: &Args, k: &str) -> Result<T, String> {
    get(a, k)?
        .parse()
        .map_err(|_| format!("--{k} is not a number"))
}

fn seed(a: &Args) -> Result<[u8; 32], String> {
    let path = get(a, "seed-file")?;
    hex32(&std::fs::read_to_string(path).map_err(|e| format!("cannot read the seed file: {e}"))?)
}

fn cosigner(a: &Args) -> Result<Option<[u8; 32]>, String> {
    a.get("cosigner")
        .map(|s| key(s).map(|k| k.to_bytes()))
        .transpose()
}

fn run(argv: &[String]) -> Result<String, String> {
    let cmd = argv
        .first()
        .ok_or("no command (keys, code-hash, init-data, guard-address, sign)")?;
    let a = parse(&argv[1..])?;
    match cmd.as_str() {
        "keys" => {
            let s = seed(&a)?;
            let epoch = a
                .get("epoch")
                .map(|e| e.parse::<u32>())
                .transpose()
                .map_err(|_| "bad --epoch")?
                .unwrap_or(0);
            let tree = tree_key(s, epoch).build();
            Ok(format!(
                "{{\"epoch\":{epoch},\"root\":\"{}\",\"pub_seed\":\"{}\"}}",
                hex::encode(tree.root()),
                hex::encode(pub_seed_of(&s))
            ))
        }
        "code-hash" => {
            let mut bytes = std::fs::read(get(&a, "file")?).map_err(|e| e.to_string())?;
            let elf_len = bytes.len();
            if let Some(len) = a.get("len") {
                let len: usize = len.parse().map_err(|_| "bad --len")?;
                if len < bytes.len() {
                    return Err("--len is shorter than the file".into());
                }
                bytes.resize(len, 0);
            }
            Ok(format!(
                "{{\"elf_bytes\":{elf_len},\"buffer_bytes\":{},\"code_hash\":\"{}\"}}",
                bytes.len(),
                hex::encode(keccak(&[&bytes]))
            ))
        }
        "init-data" => {
            let c = cosigner(&a)?;
            let d = init_data(
                &hex32(get(&a, "cluster")?)?,
                &hex32(get(&a, "root")?)?,
                &hex32(get(&a, "pub-seed")?)?,
                num(&a, "delay")?,
                c.as_ref(),
            );
            Ok(format!("{{\"data\":\"{}\"}}", hex::encode(d)))
        }
        "guard-address" => {
            let program = key(get(&a, "program")?)?;
            let c = cosigner(&a)?;
            let id = guard_id(
                &hex32(get(&a, "cluster")?)?,
                &key(get(&a, "target")?)?.to_bytes(),
                &hex32(get(&a, "root")?)?,
                &hex32(get(&a, "pub-seed")?)?,
                num(&a, "delay")?,
                c.as_ref(),
            );
            let (pda, _) = Pubkey::find_program_address(&[GUARD_SEED, &id], &program);
            Ok(format!(
                "{{\"guard\":\"{pda}\",\"guard_id\":\"{}\"}}",
                hex::encode(id)
            ))
        }
        "sign" => {
            let s = seed(&a)?;
            let epoch: u32 = num(&a, "epoch")?;
            let signed = Signed {
                leaf: num(&a, "leaf")?,
                expires_at: num(&a, "expires")?,
            };
            let action = match get(&a, "action")? {
                "propose-upgrade" => Action::ProposeUpgrade {
                    buffer: key(get(&a, "buffer")?)?.to_bytes(),
                    code_hash: hex32(get(&a, "code-hash")?)?,
                    spill: key(get(&a, "spill")?)?.to_bytes(),
                },
                "set-authority" => Action::ProposeSetAuthority {
                    new_authority: match get(&a, "new-authority")? {
                        "none" => [0u8; 32],
                        k => key(k)?.to_bytes(),
                    },
                },
                "cancel" => Action::Cancel,
                "rotate" => Action::Rotate {
                    new_root: hex32(get(&a, "new-root")?)?,
                },
                other => return Err(format!("unknown action {other}")),
            };
            let d = digest(
                &hex32(get(&a, "cluster")?)?,
                &key(get(&a, "program")?)?.to_bytes(),
                &key(get(&a, "guard")?)?.to_bytes(),
                &key(get(&a, "target")?)?.to_bytes(),
                epoch,
                &signed,
                &action,
            );
            let tree = tree_key(s, epoch).build();
            let proof = tree.prove(signed.leaf, &d);
            Ok(format!(
                "{{\"digest\":\"{}\",\"data\":\"{}\"}}",
                hex::encode(d),
                hex::encode(signed_data(&signed, &proof, &action))
            ))
        }
        other => Err(format!("unknown command {other}")),
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(out) => println!("{out}"),
        Err(e) => {
            eprintln!("guard-tool: {e}");
            std::process::exit(2);
        }
    }
}
