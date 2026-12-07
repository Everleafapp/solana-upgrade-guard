/**
 * End to end on a local solana-test-validator (scripts/e2e.sh starts one with the guard loaded):
 *
 *   1. deploy sample v1 as an upgradeable program, with a throwaway authority
 *   2. hand its upgrade authority to a guard PDA and initialise the guard, in one transaction
 *   3. write sample v2 into a buffer whose authority is the guard
 *   4. propose the upgrade (leaf 0), cancel it (leaf 1), see execute refuse
 *   5. propose again (leaf 2), see execute refuse before the delay, wait, execute
 *   6. call the sample: it now says "sample v2"
 *
 *   node run.mjs --rpc http://127.0.0.1:8899 --guard-program <id> [--delay 8]
 *
 * Every key and the WOTS secret are throwaway, made in a temporary folder that is deleted at the end. Refuses any
 * RPC that is not a local validator.
 */
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { randomBytes } from "node:crypto";
import { fileURLToPath } from "node:url";
import { Connection, Keypair, LAMPORTS_PER_SOL, PublicKey, Transaction, TransactionInstruction, sendAndConfirmTransaction } from "@solana/web3.js";
import { v1Wire } from "./v1.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const arg = (n, d) => {
  const i = process.argv.indexOf(`--${n}`);
  return i >= 0 ? process.argv[i + 1] : d;
};
const rpc = arg("rpc", "http://127.0.0.1:8899");
if (!/^http:\/\/(127\.0\.0\.1|localhost)[:/]/.test(rpc)) throw new Error("local validators only");
const guardProgram = new PublicKey(arg("guard-program"));
const delay = Number(arg("delay", "8"));
const solanaBin = process.env.SOLANA_BIN ? join(process.env.SOLANA_BIN, "solana") : "solana";
const LOADER = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");
const MAINNET = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const DEVNET = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";
const TESTNET = "4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY";

const conn = new Connection(rpc, "confirmed");
const genesis = await conn.getGenesisHash();
if ([MAINNET, DEVNET, TESTNET].includes(genesis)) throw new Error("refusing a public cluster");
const cluster = Buffer.from(new PublicKey(genesis).toBytes()).toString("hex");

const tmp = mkdtempSync(join(tmpdir(), "guard-e2e-"));
const log = [];
const note = (k, v) => {
  log.push([k, v]);
  console.log(k.padEnd(28), v);
};
const tool = (...a) => JSON.parse(execFileSync(join(ROOT, "target/release/guard-tool"), a, { encoding: "utf8" }));
const solana = (...a) => execFileSync(solanaBin, ["-u", rpc, ...a], { encoding: "utf8" });

async function send(ixs, signers) {
  return sendAndConfirmTransaction(conn, new Transaction().add(...ixs), signers, { commitment: "confirmed" });
}

async function sendV1(ixs, signers) {
  const { blockhash, lastValidBlockHeight } = await conn.getLatestBlockhash("confirmed");
  const wire = v1Wire(ixs, signers, blockhash);
  const sig = await conn.sendRawTransaction(wire, { preflightCommitment: "confirmed" });
  const r = await conn.confirmTransaction({ signature: sig, blockhash, lastValidBlockHeight }, "confirmed");
  if (r.value.err) throw new Error(`${sig} failed: ${JSON.stringify(r.value.err)}`);
  return { sig, bytes: wire.length };
}

async function expectFail(p, code) {
  try {
    await p;
  } catch (e) {
    const s = String(e.message ?? e) + JSON.stringify(e.logs ?? "");
    if (s.includes(`"Custom":${code}`) || s.includes(`custom program error: 0x${code.toString(16)}`)) return;
    throw new Error(`expected custom error ${code}, got: ${s.slice(0, 400)}`);
  }
  throw new Error(`expected custom error ${code}, but it succeeded`);
}

/** Call the sample and return its log line. A program deployed or upgraded in this slot runs from the next one. */
async function sampleSays(program, want) {
  for (let i = 0; ; i++) {
    try {
      // Vary the data so each try is a new transaction.
      const sig = await send([new TransactionInstruction({ programId: program, keys: [], data: Buffer.from([i]) })], [owner]);
      const tx = await conn.getTransaction(sig, { commitment: "confirmed", maxSupportedTransactionVersion: 1 });
      const line = tx.meta.logMessages.find((l) => l.includes("sample v")) ?? "";
      if (!want || line.includes(want) || i >= 10) return line;
    } catch (e) {
      if (i >= 10) throw e;
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
}

const owner = Keypair.generate();
const ownerFile = join(tmp, "owner.json");
writeFileSync(ownerFile, JSON.stringify([...owner.secretKey]), { mode: 0o600 });
const seedFile = join(tmp, "wots.seed");
writeFileSync(seedFile, randomBytes(32).toString("hex"), { mode: 0o600 });

try {
  await conn.confirmTransaction(await conn.requestAirdrop(owner.publicKey, 20 * LAMPORTS_PER_SOL), "confirmed");

  // 1. sample v1, upgradeable, authority = owner
  const sampleKp = Keypair.generate();
  const sampleFile = join(tmp, "sample.json");
  writeFileSync(sampleFile, JSON.stringify([...sampleKp.secretKey]), { mode: 0o600 });
  solana("program", "deploy", join(ROOT, "target/deploy/guard_sample.so"), "--program-id", sampleFile, "--keypair", ownerFile, "--upgrade-authority", ownerFile);
  const target = sampleKp.publicKey;
  const [programdata] = PublicKey.findProgramAddressSync([target.toBuffer()], LOADER);
  note("sample deployed", target.toBase58());
  note("sample says", await sampleSays(target, "sample v1"));

  // 2. guard keys and address; SetAuthority + Init in one transaction
  const keys = tool("keys", "--seed-file", seedFile);
  const gArgs = ["--program", guardProgram.toBase58(), "--cluster", cluster, "--target", target.toBase58(), "--root", keys.root, "--pub-seed", keys.pub_seed, "--delay", String(delay)];
  const { guard: guardAddr } = tool("guard-address", ...gArgs);
  const guard = new PublicKey(guardAddr);
  const setAuth = new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: programdata, isSigner: false, isWritable: true },
      { pubkey: owner.publicKey, isSigner: true, isWritable: false },
      { pubkey: guard, isSigner: false, isWritable: false },
    ],
    data: Buffer.from([4, 0, 0, 0]),
  });
  const init = new TransactionInstruction({
    programId: guardProgram,
    keys: [
      { pubkey: guard, isSigner: false, isWritable: true },
      { pubkey: owner.publicKey, isSigner: true, isWritable: true },
      { pubkey: target, isSigner: false, isWritable: false },
      { pubkey: programdata, isSigner: false, isWritable: false },
      { pubkey: PublicKey.default, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(tool("init-data", "--cluster", cluster, "--root", keys.root, "--pub-seed", keys.pub_seed, "--delay", String(delay)).data, "hex"),
  });
  await send([setAuth, init], [owner]);
  note("guard initialised", guard.toBase58());
  note("upgrade authority", solana("program", "show", target.toBase58()).match(/Authority: (\S+)/)[1] === guard.toBase58() ? "the guard" : "NOT the guard");

  // 3. buffer with v2, authority handed to the guard
  const out = solana("program", "write-buffer", join(ROOT, "target/deploy/guard_sample_v2.so"), "--keypair", ownerFile, "--buffer-authority", ownerFile);
  const buffer = new PublicKey(out.match(/Buffer: (\S+)/)[1]);
  solana("program", "set-buffer-authority", buffer.toBase58(), "--new-buffer-authority", guard.toBase58(), "--keypair", ownerFile, "--buffer-authority", ownerFile);
  const bufData = (await conn.getAccountInfo(buffer)).data;
  const hash = tool("code-hash", "--file", join(ROOT, "target/deploy/guard_sample_v2.so"), "--len", String(bufData.length - 37));
  note("buffer", `${buffer.toBase58()} (${bufData.length - 37} bytes)`);

  const sArgs = ["--seed-file", seedFile, "--epoch", "0", "--program", guardProgram.toBase58(), "--guard", guard.toBase58(), "--target", target.toBase58(), "--cluster", cluster];
  const expires = String(Math.floor(Date.now() / 1000) + 3600);
  const signedIx = (leaf, action, extra, withBuffer) =>
    new TransactionInstruction({
      programId: guardProgram,
      keys: [
        { pubkey: guard, isSigner: false, isWritable: true },
        { pubkey: owner.publicKey, isSigner: true, isWritable: false },
        ...(withBuffer ? [{ pubkey: buffer, isSigner: false, isWritable: false }] : []),
      ],
      data: Buffer.from(tool("sign", ...sArgs, "--leaf", String(leaf), "--expires", expires, "--action", action, ...extra).data, "hex"),
    });
  const upgradeArgs = ["--buffer", buffer.toBase58(), "--code-hash", hash.code_hash, "--spill", owner.publicKey.toBase58()];
  const executeIx = new TransactionInstruction({
    programId: guardProgram,
    keys: [
      { pubkey: guard, isSigner: false, isWritable: true },
      { pubkey: programdata, isSigner: false, isWritable: true },
      { pubkey: target, isSigner: false, isWritable: true },
      { pubkey: buffer, isSigner: false, isWritable: true },
      { pubkey: owner.publicKey, isSigner: false, isWritable: true },
      { pubkey: new PublicKey("SysvarRent111111111111111111111111111111111"), isSigner: false, isWritable: false },
      { pubkey: new PublicKey("SysvarC1ock11111111111111111111111111111111"), isSigner: false, isWritable: false },
      { pubkey: LOADER, isSigner: false, isWritable: false },
    ],
    data: Buffer.from([2]),
  });

  // 4. propose, cancel, execute refused
  const p0 = await sendV1([signedIx(0, "propose-upgrade", upgradeArgs, true)], [owner]);
  note("propose (leaf 0)", `v1 transaction, ${p0.bytes} bytes`);
  const c1 = await sendV1([signedIx(1, "cancel", [], false)], [owner]);
  note("cancel (leaf 1)", `v1 transaction, ${c1.bytes} bytes`);
  await expectFail(send([executeIx], [owner]), 8);
  note("execute after cancel", "refused (NothingPending)");

  // 5. propose again, too early, then after the delay
  const p2 = await sendV1([signedIx(2, "propose-upgrade", upgradeArgs, true)], [owner]);
  note("propose (leaf 2)", `v1 transaction, ${p2.bytes} bytes`);
  await expectFail(send([executeIx], [owner]), 9);
  note("execute before the delay", "refused (NotReady)");
  await expectFail(sendV1([signedIx(2, "cancel", [], false)], [owner]), 5);
  note("leaf 2 again", "refused (LeafUsed)");
  await new Promise((r) => setTimeout(r, (delay + 2) * 1000));
  const ex = await send([executeIx], [owner]);
  const exTx = await conn.getTransaction(ex, { commitment: "confirmed", maxSupportedTransactionVersion: 1 });
  note("execute after the delay", `upgraded, ${exTx.meta.computeUnitsConsumed} CU`);

  // 6. the program is v2
  const says = await sampleSays(target, "sample v2");
  note("sample says", says);
  if (!says.includes("sample v2")) throw new Error("the upgrade did not take effect");
  note("result", "PASS");
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
writeFileSync(join(ROOT, "target", "e2e-last.json"), JSON.stringify(log, null, 2));
