/**
 * End to end with a real Squads v4 multisig as the guard's co-signer, on a local solana-test-validator that has the
 * Squads v4 program and its program config cloned from mainnet (scripts/e2e-squads.sh), or on devnet (where Squads v4
 * is deployed at the same address):
 *
 *   1. a 2-of-3 Squads multisig; its vault (index 0) becomes the guard's co-signer
 *   2. sample v1 deployed; upgrade authority handed to the guard (delay --delay seconds, co-signer = Squads vault)
 *   3. propose an upgrade with a one-time key; the multisig vetoes it (vault transaction -> CosignerCancel)
 *   4. propose again; the multisig approves the guard's Execute; executing before the delay is refused by the guard
 *      inside the Squads call; after the delay the multisig executes it and the program is upgraded
 *   5. propose handing the upgrade authority to the Squads vault; the multisig executes it after the delay
 *   6. the multisig upgrades the program on its own (no guard any more)
 *   with refusals on the way: no co-signer, a stranger as co-signer, one approval of two, a non-member approving,
 *   a reused one-time key, a stranger's veto.
 *
 *   node squads.mjs --rpc <url> --guard-program <id> [--delay 30] [--payer <keypair file>] [--out <json>]
 *
 * Every key and the WOTS secret are throwaway, made in a temporary folder deleted at the end. Refuses mainnet and
 * testnet; devnet needs --payer (a funded devnet keypair) and --devnet.
 */
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { randomBytes } from "node:crypto";
import { fileURLToPath } from "node:url";
import {
  ComputeBudgetProgram,
  Connection,
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  SystemProgram,
  Transaction,
  TransactionInstruction,
  TransactionMessage,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import * as multisig from "@sqds/multisig";
import { v1Wire } from "./v1.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const arg = (n, d) => {
  const i = process.argv.indexOf(`--${n}`);
  return i >= 0 ? process.argv[i + 1] : d;
};
const rpc = arg("rpc", "http://127.0.0.1:8899");
const guardProgram = new PublicKey(arg("guard-program"));
const delay = Number(arg("delay", "30"));
const outFile = arg("out");
const solanaBin = process.env.SOLANA_BIN ? join(process.env.SOLANA_BIN, "solana") : "solana";
const LOADER = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");
const RENT = new PublicKey("SysvarRent111111111111111111111111111111111");
const CLOCK = new PublicKey("SysvarC1ock11111111111111111111111111111111");
const MAINNET = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const DEVNET = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";
const TESTNET = "4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY";
const { Permissions } = multisig.types;

const conn = new Connection(rpc, "confirmed");
const genesis = await conn.getGenesisHash();
const local = /^http:\/\/(127\.0\.0\.1|localhost)[:/]/.test(rpc);
if (genesis === MAINNET || genesis === TESTNET) throw new Error("refusing mainnet and testnet");
if (genesis === DEVNET && !process.argv.includes("--devnet")) throw new Error("devnet needs --devnet");
if (!local && genesis !== DEVNET) throw new Error("local validator or devnet only");
const network = genesis === DEVNET ? "devnet" : "local";
const cluster = Buffer.from(new PublicKey(genesis).toBytes()).toString("hex");

const squadsInfo = await conn.getAccountInfo(multisig.PROGRAM_ID);
if (!squadsInfo?.executable) throw new Error("the Squads v4 program is not on this cluster");

const tmp = mkdtempSync(join(tmpdir(), "guard-squads-"));
const rows = [];
let failures = 0;
const row = (step, result, extra = {}) => {
  const pass = extra.expect ? result === extra.expect : result === "ok";
  if (!pass) failures++;
  rows.push({ step, result, ...extra });
  const m = [extra.bytes ? `bytes ${extra.bytes}` : "", extra.cu ? `CU ${extra.cu}` : ""].filter(Boolean).join("  ");
  console.log(`${pass ? "PASS" : "FAIL"}  ${step}: ${result}${m ? "  " + m : ""}`);
};
const tool = (...a) => JSON.parse(execFileSync(join(ROOT, "target/release/guard-tool"), a, { encoding: "utf8" }));
const solana = (...a) => execFileSync(solanaBin, ["-u", rpc, ...a], { encoding: "utf8" });

async function measure(sig) {
  for (let i = 0; i < 40; i++) {
    const r = await fetch(rpc, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getTransaction", params: [sig, { encoding: "base64", maxSupportedTransactionVersion: 1, commitment: "confirmed" }] }),
    }).then((x) => x.json());
    if (r.result) return { bytes: Buffer.from(r.result.transaction[0], "base64").length, cu: r.result.meta.computeUnitsConsumed };
    await new Promise((res) => setTimeout(res, 300));
  }
  throw new Error(`${sig} not found`);
}

const GUARD_ERRORS = ["InvalidGuard", "AlreadyInitialized", "ZeroRoot", "Expired", "LeafOutOfRange", "LeafUsed", "BadSignature", "ReservedLeafAction", "NothingPending", "NotReady", "InvalidTarget", "NotTheAuthority", "InvalidBuffer", "CodeHashMismatch", "PendingMismatch", "MissingCosigner", "InvalidDelay"];

/** Which program refused and why: the guard's error name, or the Squads (Anchor) error name. */
function refusal(e) {
  const logs = (e.logs ?? []).join("\n");
  const text = String(e.message ?? e) + "\n" + logs;
  const anchor = /Error Code: (\w+)/.exec(text);
  if (anchor) return `Squads ${anchor[1]}`;
  // The guard's custom error, also when it fails inside the Squads call.
  const guardFail = new RegExp(`Program ${guardProgram.toBase58()} failed: custom program error: 0x([0-9a-f]+)`).exec(text);
  if (guardFail) return `guard ${GUARD_ERRORS[parseInt(guardFail[1], 16)]}`;
  const top = /custom program error: 0x([0-9a-f]+)/.exec(text);
  if (top) return `guard ${GUARD_ERRORS[parseInt(top[1], 16)]}`;
  return text.slice(0, 200);
}

async function send(ixs, signers, cu) {
  const all = cu ? [ComputeBudgetProgram.setComputeUnitLimit({ units: cu }), ...ixs] : ixs;
  return sendAndConfirmTransaction(conn, new Transaction().add(...all), signers, { commitment: "confirmed" });
}
async function sendV1(ixs, signers) {
  const { blockhash, lastValidBlockHeight } = await conn.getLatestBlockhash("confirmed");
  const wire = v1Wire(ixs, signers, blockhash);
  const sig = await conn.sendRawTransaction(wire, { preflightCommitment: "confirmed" });
  const r = await conn.confirmTransaction({ signature: sig, blockhash, lastValidBlockHeight }, "confirmed");
  if (r.value.err) throw new Error(`${sig} failed: ${JSON.stringify(r.value.err)}`);
  return sig;
}
async function ok(step, fn) {
  try {
    const sig = await fn();
    const m = await measure(sig);
    row(step, "ok", { sig, ...m });
    return sig;
  } catch (e) {
    row(step, refusal(e));
    throw e;
  }
}
async function refused(step, expect, fn) {
  try {
    await fn();
    row(step, "not refused", { expect });
  } catch (e) {
    row(step, refusal(e), { expect });
  }
}

async function sampleSays(program, want) {
  for (let i = 0; ; i++) {
    try {
      const sig = await send([new TransactionInstruction({ programId: program, keys: [], data: Buffer.from([i, ...randomBytes(4)]) })], [payer]);
      const tx = await conn.getTransaction(sig, { commitment: "confirmed", maxSupportedTransactionVersion: 1 });
      const line = tx.meta.logMessages.find((l) => l.includes("sample v")) ?? "";
      if (line.includes(want) || i >= 10) return line;
    } catch (e) {
      if (i >= 10) throw e;
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
}
const keyFile = (name, kp) => {
  const f = join(tmp, `${name}.json`);
  writeFileSync(f, JSON.stringify([...kp.secretKey]), { mode: 0o600 });
  return f;
};

const payer = arg("payer") ? Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(arg("payer"), "utf8")))) : Keypair.generate();
if (network === "devnet" && !arg("payer")) throw new Error("devnet needs --payer");
const payerFile = keyFile("payer", payer);
const [m1, m2, m3, outsider] = [Keypair.generate(), Keypair.generate(), Keypair.generate(), Keypair.generate()];
const seedFile = join(tmp, "wots.seed");
writeFileSync(seedFile, randomBytes(32).toString("hex"), { mode: 0o600 });

try {
  if (local) await conn.confirmTransaction(await conn.requestAirdrop(payer.publicKey, 50 * LAMPORTS_PER_SOL), "confirmed");
  await send([m1, m2, m3, outsider].map((k) => SystemProgram.transfer({ fromPubkey: payer.publicKey, toPubkey: k.publicKey, lamports: 0.05 * LAMPORTS_PER_SOL })), [payer]);
  const squadsData = new PublicKey(squadsInfo.data.subarray(4, 36));
  const squadsCode = (await conn.getAccountInfo(squadsData)).data;
  row(`Squads v4 program ${multisig.PROGRAM_ID.toBase58()} present (${squadsCode.length - 45} bytes of program data)`, "ok");

  // 1. A 2-of-3 Squads multisig, no time lock (the guard's delay is the time lock here), no config authority.
  const [programConfigPda] = multisig.getProgramConfigPda({});
  const programConfig = await multisig.accounts.ProgramConfig.fromAccountAddress(conn, programConfigPda);
  const createKey = Keypair.generate();
  const [msPda] = multisig.getMultisigPda({ createKey: createKey.publicKey });
  const [vault] = multisig.getVaultPda({ multisigPda: msPda, index: 0 });
  await ok("Squads multisigCreateV2: 2 of 3, time lock 0", () =>
    send(
      [
        multisig.instructions.multisigCreateV2({
          treasury: programConfig.treasury,
          creator: payer.publicKey,
          multisigPda: msPda,
          configAuthority: null,
          threshold: 2,
          members: [m1, m2, m3].map((k) => ({ key: k.publicKey, permissions: Permissions.all() })),
          timeLock: 0,
          createKey: createKey.publicKey,
          rentCollector: null,
        }),
      ],
      [payer, createKey],
    ),
  );
  row(`multisig ${msPda.toBase58()}, vault ${vault.toBase58()}`, "ok");

  // Squads helpers: wrap instructions in a vault transaction, propose, approve, execute.
  let nextIndex = 0n;
  async function vaultTx(label, ixs) {
    const ms = await multisig.accounts.Multisig.fromAccountAddress(conn, msPda, "confirmed");
    const index = BigInt(ms.transactionIndex.toString()) + 1n;
    nextIndex = index;
    const { blockhash } = await conn.getLatestBlockhash("confirmed");
    const message = new TransactionMessage({ payerKey: vault, recentBlockhash: blockhash, instructions: ixs });
    await ok(`Squads #${index} ${label}: vaultTransactionCreate + proposalCreate (member 1)`, () =>
      send(
        [
          multisig.instructions.vaultTransactionCreate({ multisigPda: msPda, transactionIndex: index, creator: m1.publicKey, rentPayer: payer.publicKey, vaultIndex: 0, ephemeralSigners: 0, transactionMessage: message }),
          multisig.instructions.proposalCreate({ multisigPda: msPda, transactionIndex: index, creator: m1.publicKey, rentPayer: payer.publicKey }),
        ],
        [payer, m1],
      ),
    );
    return index;
  }
  const approve = (index, member, n) =>
    ok(`Squads #${index}: approve (member ${n})`, () => send([multisig.instructions.proposalApprove({ multisigPda: msPda, transactionIndex: index, member: member.publicKey })], [payer, member]));
  async function executeIx(index) {
    const { instruction } = await multisig.instructions.vaultTransactionExecute({ connection: conn, multisigPda: msPda, transactionIndex: index, member: m1.publicKey });
    return instruction;
  }
  const execute = async (index) => send([await executeIx(index)], [payer, m1], 400_000);

  // 2. sample v1, the guard with the Squads vault as co-signer.
  const sampleKp = Keypair.generate();
  solana("program", "deploy", join(ROOT, "target/deploy/guard_sample.so"), "--program-id", keyFile("sample", sampleKp), "--keypair", payerFile, "--upgrade-authority", payerFile);
  const target = sampleKp.publicKey;
  const [programdata] = PublicKey.findProgramAddressSync([target.toBuffer()], LOADER);
  row(`sample deployed ${target.toBase58()}: ${await sampleSays(target, "sample v1")}`, "ok");
  const keys = tool("keys", "--seed-file", seedFile);
  const gArgs = ["--program", guardProgram.toBase58(), "--cluster", cluster, "--target", target.toBase58(), "--root", keys.root, "--pub-seed", keys.pub_seed, "--delay", String(delay), "--cosigner", vault.toBase58()];
  const guard = new PublicKey(tool("guard-address", ...gArgs).guard);
  const setAuth = new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: programdata, isSigner: false, isWritable: true },
      { pubkey: payer.publicKey, isSigner: true, isWritable: false },
      { pubkey: guard, isSigner: false, isWritable: false },
    ],
    data: Buffer.from([4, 0, 0, 0]),
  });
  const init = new TransactionInstruction({
    programId: guardProgram,
    keys: [
      { pubkey: guard, isSigner: false, isWritable: true },
      { pubkey: payer.publicKey, isSigner: true, isWritable: true },
      { pubkey: target, isSigner: false, isWritable: false },
      { pubkey: programdata, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(tool("init-data", "--cluster", cluster, "--root", keys.root, "--pub-seed", keys.pub_seed, "--delay", String(delay), "--cosigner", vault.toBase58()).data, "hex"),
  });
  await ok(`loader SetAuthority to the guard + guard Init (delay ${delay} s, co-signer = Squads vault)`, () => send([setAuth, init], [payer]));
  const authority = () => solana("program", "show", target.toBase58()).match(/Authority: (\S+)/)[1];
  row(`upgrade authority is the guard ${guard.toBase58()}`, authority() === guard.toBase58() ? "ok" : "not the guard");

  // Buffer with v2, authority handed to the guard.
  const out = solana("program", "write-buffer", join(ROOT, "target/deploy/guard_sample_v2.so"), "--keypair", payerFile, "--buffer-authority", payerFile);
  const buffer = new PublicKey(out.match(/Buffer: (\S+)/)[1]);
  solana("program", "set-buffer-authority", buffer.toBase58(), "--new-buffer-authority", guard.toBase58(), "--keypair", payerFile, "--buffer-authority", payerFile);
  const bufLen = (await conn.getAccountInfo(buffer)).data.length - 37;
  const hash = tool("code-hash", "--file", join(ROOT, "target/deploy/guard_sample_v2.so"), "--len", String(bufLen));
  row(`buffer ${buffer.toBase58()} with sample v2 (${bufLen} bytes), authority = guard`, "ok");

  const sArgs = ["--seed-file", seedFile, "--epoch", "0", "--program", guardProgram.toBase58(), "--guard", guard.toBase58(), "--target", target.toBase58(), "--cluster", cluster];
  const expires = async () => {
    const c = await conn.getAccountInfo(CLOCK);
    return String(c.data.readBigInt64LE(32) + 3600n);
  };
  const signedIx = async (leaf, action, extra, withBuffer) =>
    new TransactionInstruction({
      programId: guardProgram,
      keys: [
        { pubkey: guard, isSigner: false, isWritable: true },
        { pubkey: payer.publicKey, isSigner: true, isWritable: false },
        ...(withBuffer ? [{ pubkey: buffer, isSigner: false, isWritable: false }] : []),
      ],
      data: Buffer.from(tool("sign", ...sArgs, "--leaf", String(leaf), "--expires", await expires(), "--action", action, ...extra).data, "hex"),
    });
  const upgradeArgs = ["--buffer", buffer.toBase58(), "--code-hash", hash.code_hash, "--spill", payer.publicKey.toBase58()];
  /** The guard's Execute. `item` is the buffer (upgrade) or the new authority; `cosigner` signs when given. */
  const guardExecute = (item, cosigner, cosignerSigns = true) =>
    new TransactionInstruction({
      programId: guardProgram,
      keys: [
        { pubkey: guard, isSigner: false, isWritable: true },
        { pubkey: programdata, isSigner: false, isWritable: true },
        { pubkey: target, isSigner: false, isWritable: true },
        { pubkey: item, isSigner: false, isWritable: true },
        { pubkey: payer.publicKey, isSigner: false, isWritable: true },
        { pubkey: RENT, isSigner: false, isWritable: false },
        { pubkey: CLOCK, isSigner: false, isWritable: false },
        { pubkey: LOADER, isSigner: false, isWritable: false },
        ...(cosigner ? [{ pubkey: cosigner, isSigner: cosignerSigns, isWritable: false }] : []),
      ],
      data: Buffer.from([2]),
    });
  const cosignerCancel = (who) =>
    new TransactionInstruction({
      programId: guardProgram,
      keys: [
        { pubkey: guard, isSigner: false, isWritable: true },
        { pubkey: who, isSigner: true, isWritable: false },
      ],
      data: Buffer.from([3]),
    });
  const clockNow = async () => (await conn.getAccountInfo(CLOCK, "confirmed")).data.readBigInt64LE(32);
  /** Wait on the cluster's clock (a test validator's clock does not follow the wall clock exactly). */
  const waitUntil = async (t) => {
    while ((await clockNow()) < t) await new Promise((r) => setTimeout(r, 1000));
  };

  // 3. Propose (leaf 0); the multisig vetoes it.
  await ok("ProposeUpgrade, one-time key leaf 0 (v1 transaction)", async () => sendV1([await signedIx(0, "propose-upgrade", upgradeArgs, true)], [payer]));
  await refused("CosignerCancel signed by a stranger", "guard MissingCosigner", () => send([cosignerCancel(outsider.publicKey)], [payer, outsider]));
  const cancelIndex = await vaultTx("guard CosignerCancel", [cosignerCancel(vault)]);
  await approve(cancelIndex, m1, 1);
  await refused(`Squads #${cancelIndex}: execute with 1 approval of 2`, "Squads InvalidProposalStatus", () => execute(cancelIndex));
  await refused(`Squads #${cancelIndex}: a non-member approves`, "Squads NotAMember", () =>
    send([multisig.instructions.proposalApprove({ multisigPda: msPda, transactionIndex: cancelIndex, member: outsider.publicKey })], [payer, outsider]),
  );
  await approve(cancelIndex, m2, 2);
  await ok(`Squads #${cancelIndex}: execute -> the guard's pending upgrade is cancelled by the multisig`, () => execute(cancelIndex));
  await refused("guard Execute after the veto", "guard NothingPending", () => send([guardExecute(buffer, vault, false)], [payer]));

  // 4. Propose again (leaf 1); the multisig approves the guard's Execute.
  await refused("ProposeUpgrade with leaf 0 again", "guard LeafUsed", async () => sendV1([await signedIx(0, "propose-upgrade", upgradeArgs, true)], [payer]));
  await ok("ProposeUpgrade, leaf 1 (the delay starts)", async () => sendV1([await signedIx(1, "propose-upgrade", upgradeArgs, true)], [payer]));
  const readyAt = (await clockNow()) + BigInt(delay) + 1n;
  const upIndex = await vaultTx("guard Execute (upgrade), co-signed by the vault", [guardExecute(buffer, vault)]);
  await approve(upIndex, m1, 1);
  await approve(upIndex, m2, 2);
  await refused(`Squads #${upIndex}: execute before the guard's delay`, "guard NotReady", () => execute(upIndex));
  await waitUntil(readyAt);
  await refused("guard Execute after the delay, co-signer account present but not signing", "guard MissingCosigner", () => send([guardExecute(buffer, vault, false)], [payer]));
  await refused("guard Execute after the delay, a stranger signing as co-signer", "guard MissingCosigner", () => send([guardExecute(buffer, outsider.publicKey)], [payer, outsider]));
  const upSig = await ok(`Squads #${upIndex}: execute after the delay -> guard Execute -> loader Upgrade (Squads -> guard -> loader)`, () => execute(upIndex));
  const says = await sampleSays(target, "sample v2");
  row(`sample says: ${says}`, says.includes("sample v2") ? "ok" : "not upgraded");
  await refused(`Squads #${upIndex}: execute again`, "Squads InvalidProposalStatus", () => execute(upIndex));
  void upSig;

  // 5. Hand the upgrade authority to the multisig, through the guard.
  await ok("ProposeSetAuthority to the Squads vault, leaf 2", async () => sendV1([await signedIx(2, "set-authority", ["--new-authority", vault.toBase58()], false)], [payer]));
  const readyAt2 = (await clockNow()) + BigInt(delay) + 1n;
  const saIndex = await vaultTx("guard Execute (set authority), co-signed by the vault", [guardExecute(vault, vault)]);
  await approve(saIndex, m2, 2);
  await approve(saIndex, m3, 3);
  await waitUntil(readyAt2);
  await ok(`Squads #${saIndex}: execute -> the upgrade authority moves to the Squads vault`, () => execute(saIndex));
  row(`upgrade authority is now the Squads vault`, authority() === vault.toBase58() ? "ok" : `authority ${authority()}`);

  // 6. The multisig upgrades on its own (sample v1 back), the guard has no say any more.
  const out1 = solana("program", "write-buffer", join(ROOT, "target/deploy/guard_sample.so"), "--keypair", payerFile, "--buffer-authority", payerFile);
  const buffer1 = new PublicKey(out1.match(/Buffer: (\S+)/)[1]);
  solana("program", "set-buffer-authority", buffer1.toBase58(), "--new-buffer-authority", vault.toBase58(), "--keypair", payerFile, "--buffer-authority", payerFile);
  const loaderUpgrade = new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: programdata, isSigner: false, isWritable: true },
      { pubkey: target, isSigner: false, isWritable: true },
      { pubkey: buffer1, isSigner: false, isWritable: true },
      { pubkey: payer.publicKey, isSigner: false, isWritable: true },
      { pubkey: RENT, isSigner: false, isWritable: false },
      { pubkey: CLOCK, isSigner: false, isWritable: false },
      { pubkey: vault, isSigner: true, isWritable: false },
    ],
    data: Buffer.from([3, 0, 0, 0]),
  });
  const dIndex = await vaultTx("loader Upgrade signed by the vault (no guard)", [loaderUpgrade]);
  await approve(dIndex, m1, 1);
  await approve(dIndex, m3, 3);
  await ok(`Squads #${dIndex}: execute -> loader Upgrade`, () => execute(dIndex));
  const says1 = await sampleSays(target, "sample v1");
  row(`sample says: ${says1}`, says1.includes("sample v1") ? "ok" : "not upgraded");
  // A guard cannot take a program whose authority it does not hold.
  const seed2 = join(tmp, "wots2.seed");
  writeFileSync(seed2, randomBytes(32).toString("hex"), { mode: 0o600 });
  const keys2 = tool("keys", "--seed-file", seed2);
  const g2Args = ["--program", guardProgram.toBase58(), "--cluster", cluster, "--target", target.toBase58(), "--root", keys2.root, "--pub-seed", keys2.pub_seed, "--delay", String(delay)];
  const guard2 = new PublicKey(tool("guard-address", ...g2Args).guard);
  const init2 = new TransactionInstruction({
    programId: guardProgram,
    keys: [
      { pubkey: guard2, isSigner: false, isWritable: true },
      { pubkey: payer.publicKey, isSigner: true, isWritable: true },
      { pubkey: target, isSigner: false, isWritable: false },
      { pubkey: programdata, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(tool("init-data", "--cluster", cluster, "--root", keys2.root, "--pub-seed", keys2.pub_seed, "--delay", String(delay)).data, "hex"),
  });
  await refused("a new guard Init for the program while the Squads vault holds its authority", "guard NotTheAuthority", () => send([init2], [payer]));
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
const summary = { network, guardProgram: guardProgram.toBase58(), squadsProgram: multisig.PROGRAM_ID.toBase58(), delay, rows };
if (outFile) writeFileSync(outFile, JSON.stringify(summary, null, 2) + "\n");
console.log(failures ? `${failures} step(s) FAILED` : "result: PASS");
process.exit(failures ? 1 : 0);
