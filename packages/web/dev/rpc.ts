import {
  Keypair,
  SorobanDataBuilder,
  StrKey,
  Transaction,
  TransactionBuilder,
  hash,
  nativeToScVal,
  scValToNative,
  xdr,
} from "@stellar/stellar-sdk";
import deployment from "../../../deployments/testnet.json";
import { type World, contractOf } from "./world";

const NATIVE_ASSET = 1;
const RESOURCE_FEE = "250000";
const LEDGER_LIFETIME = 100_000;
const MISSING_ERROR = "HostError: Error(Contract, #6)";
const TOKEN_ERROR = "HostError: Error(Contract, #21)";

interface Call {
  readonly contract: string;
  readonly name: string;
  readonly arguments: unknown[];
}

type Parameters = Record<string, unknown>;

const bytes = (hex: string): Uint8Array => Uint8Array.from(Buffer.from(hex, "hex"));
const text = (value: unknown): string => Buffer.from(value as Uint8Array).toString("hex");

function parse(envelope: string): Transaction {
  const parsed = TransactionBuilder.fromXDR(envelope, deployment.network_passphrase);
  if (!(parsed instanceof Transaction)) throw new Error("fee bump transactions are not part of the fixture");
  return parsed;
}

function invocation(transaction: Transaction): Call {
  const operation = transaction.operations[0];
  if (operation?.type !== "invokeHostFunction" || operation.func.type !== "hostFunctionTypeInvokeContract") {
    throw new Error("the fixture only runs contract calls");
  }
  const { contractAddress, functionName, args } = operation.func.invokeContract;
  return {
    contract: scValToNative(new xdr.ScValAddress(contractAddress)) as string,
    name: functionName.toString(),
    arguments: args.map((argument) => scValToNative(argument) as unknown),
  };
}

const ROOT_SLOT = 1;
const HEALTHY_AGE_SECONDS = 3;
const LEDGER_SHIFT = 32n;

function treeEntry(key: string, parsed: xdr.LedgerKeyContractDataArm, world: World): object {
  const { contract, key: name, durability } = parsed.contractData;
  const roots = Buffer.concat([Buffer.alloc(world.root.length / 2), bytes(world.root)]);
  const val = nativeToScVal(
    { next_index: world.nextIndex, root_slot: ROOT_SLOT, roots },
    { type: { next_index: ["symbol", "u32"], root_slot: ["symbol", "u32"], roots: ["symbol", "bytes"] } },
  );
  const entry = new xdr.LedgerEntryDataContractData(
    new xdr.ContractDataEntry({ ext: new xdr.ExtensionPointV0(), contract, key: name, durability, val }),
  );
  return { key, xdr: entry.toXDR("base64"), lastModifiedLedgerSeq: world.ledger };
}

function ledgerEntry(key: string, world: World): object | undefined {
  const parsed = xdr.LedgerKey.fromXDR(key, "base64");
  if (parsed.type === "contractData") return treeEntry(key, parsed, world);
  if (parsed.type !== "account") return {};
  const account = StrKey.encodeEd25519PublicKey(parsed.account.accountId.ed25519.toBytes());
  if (!world.exists(account)) return undefined;
  const entry = new xdr.LedgerEntryDataAccount(
    new xdr.AccountEntry({
      accountId: parsed.account.accountId,
      balance: world.balance(account, NATIVE_ASSET),
      seqNum: 1n,
      numSubEntries: 0,
      inflationDest: null,
      flags: 0,
      homeDomain: "",
      thresholds: new Uint8Array([1, 0, 0, 0]),
      signers: [],
      ext: new xdr.AccountEntryExtV0(),
    }),
  );
  return { key, xdr: entry.toXDR("base64"), lastModifiedLedgerSeq: world.ledger };
}

function evaluate(call: Call, world: World): xdr.ScVal {
  if (call.contract === deployment.pool) {
    if (call.name === "root") return nativeToScVal(bytes(world.root));
    if (call.name === "next_index") return nativeToScVal(world.nextIndex, { type: "u32" });
    if (call.name === "deposit") {
      const [from, asset, amount] = call.arguments as [string, number, bigint];
      if (world.balance(from, asset) < amount) throw new Error(TOKEN_ERROR);
      return nativeToScVal(world.nextIndex, { type: "u32" });
    }
  }
  if (call.contract === deployment.soroswap.router && call.name === "router_get_amounts_out") {
    const [amount, path] = call.arguments as [bigint, unknown[]];
    const assets = path.map((hop) => world.asset(contractOf(hop)));
    return nativeToScVal([amount, world.amountOut(assets[0]!, assets[1]!, amount)], { type: "i128" });
  }
  if (world.asset(call.contract) > 0 && call.name === "balance") {
    if (!world.exists(String(call.arguments[0])) && String(call.arguments[0]).startsWith("G")) throw new Error(MISSING_ERROR);
    return nativeToScVal(world.balance(String(call.arguments[0]), world.asset(call.contract)), { type: "i128" });
  }
  throw new Error(`the fixture has no ${call.name}`);
}

function simulate(envelope: string, world: World): object {
  const call = invocation(parse(envelope));
  try {
    return {
      latestLedger: world.ledger,
      minResourceFee: RESOURCE_FEE,
      transactionData: new SorobanDataBuilder().build().toXDR("base64"),
      events: [],
      results: [{ auth: [], xdr: evaluate(call, world).toXDR("base64") }],
    };
  } catch (error) {
    return { latestLedger: world.ledger, events: [], error: error instanceof Error ? error.message : String(error) };
  }
}

function send(envelope: string, world: World): object {
  const transaction = parse(envelope);
  const digest = transaction.hash();
  const isSigned = transaction.signatures.some((signature) =>
    Keypair.fromPublicKey(transaction.source).verify(digest, signature.signature.toBytes()),
  );
  const answer = { hash: text(digest), latestLedger: world.ledger, latestLedgerCloseTime: "0" };
  if (!isSigned) return { ...answer, status: "ERROR" };
  const { name, arguments: values } = invocation(transaction);
  if (name !== "deposit") return { ...answer, status: "ERROR" };
  const [from, asset, amount, inner] = values as [string, number, bigint, Uint8Array];
  world.deposit(from, asset, amount, text(inner), answer.hash);
  world.pay(from, BigInt(transaction.fee));
  return { ...answer, status: "PENDING" };
}

function follow(transaction: string, world: World): object {
  const settled = world.settled(transaction);
  const answer = { txHash: transaction, latestLedger: world.ledger, latestLedgerCloseTime: 0, oldestLedger: 0, oldestLedgerCloseTime: 0 };
  return settled
    ? { ...answer, status: settled.isSuccess ? "SUCCESS" : "FAILED", ledger: settled.ledger }
    : { ...answer, status: "NOT_FOUND" };
}

export function answerRpc(method: string, parameters: Parameters, world: World): object {
  switch (method) {
    case "getLatestLedger":
      return { id: text(hash("fixture")), protocolVersion: 30, sequence: world.ledger };
    case "getNetwork":
      return { passphrase: deployment.network_passphrase, protocolVersion: 30 };
    case "getHealth":
      return { status: "healthy", latestLedger: world.ledger, latestLedgerCloseTime: String(Math.floor(Date.now() / 1_000) - HEALTHY_AGE_SECONDS), oldestLedger: 1, ledgerRetentionWindow: LEDGER_LIFETIME };
    case "getEvents":
      return { events: [], cursor: `${BigInt(world.ledger + 1) << LEDGER_SHIFT}-0`, latestLedger: world.ledger };
    case "getLedgerEntries":
      return { latestLedger: world.ledger, entries: (parameters.keys as string[]).map((key) => ledgerEntry(key, world)).filter((entry) => entry !== undefined) };
    case "simulateTransaction":
      return simulate(String(parameters.transaction), world);
    case "sendTransaction":
      return send(String(parameters.transaction), world);
    case "getTransaction":
      return follow(String(parameters.hash), world);
    default:
      throw new Error(`the fixture has no ${method}`);
  }
}

