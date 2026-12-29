import { Account, Address, Contract, Keypair, StrKey, type Transaction, TransactionBuilder, nativeToScVal, rpc, scValToNative, xdr } from "@stellar/stellar-sdk";
import { type Asset, assetById, contracts, network } from "../config";
import { Malformed, NotLanded, isOutage } from "../errors";
import type { DepositCall, PoolEvent } from "../wasm/client_wasm.js";
import { decodeEvent, toHex } from "./events";
import { type Ask, onOneServer } from "./servers";

const VIEW_FEE = "100";
const INCLUSION_FEE = "10000";
const DEPOSIT_TIMEOUT_SECONDS = 180;
const EVENTS_PER_PAGE = 1_000;
const MAXIMUM_PAGES = 1_000;
const LEDGER_SHIFT = 32n;
const HOP_BYTES = 32;
const ROOT_BYTES = 32;
const TREE_KEY = "Tree";
const REFERENCE_DIVISOR = 10n;
const BASE_RESERVE = 5_000_000n;
const ACCOUNT_RESERVES = 2n;
export const NEW_ACCOUNT_MINIMUM = BASE_RESERVE * ACCOUNT_RESERVES;

const POOL_ERRORS: Record<number, string> = {
  3: "the pool does not list this asset",
  6: "deposits are paused by the pool admin",
  7: "swaps are paused by the pool admin",
  13: "this note is already in the pool",
  14: "the pool is full",
  20: "the pool would hold more than it can track",
  21: "the token transfer failed, check the account balance",
};

export interface PoolState {
  readonly ledger: number;
  readonly nextIndex: number;
  readonly root: string;
}

export interface PreparedTransaction {
  readonly transaction: Transaction;
  readonly networkFee: bigint;
}

function simulationFailure(error: string): Error {
  const code = /Error\(Contract, #(\d+)\)/.exec(error)?.[1];
  const reason = code === undefined ? undefined : POOL_ERRORS[Number(code)];
  return new NotLanded(`The network would reject this transaction${reason ? `: ${reason}` : ""}.`);
}

async function view(ask: Ask, contract: string, name: string, ...values: xdr.ScVal[]): Promise<unknown> {
  const transaction = new TransactionBuilder(new Account(contracts.viewer, "0"), {
    fee: VIEW_FEE,
    networkPassphrase: network.passphrase,
  })
    .addOperation(new Contract(contract).call(name, ...values))
    .setTimeout(0)
    .build();
  const simulation = await ask((server) => server.simulateTransaction(transaction));
  if (rpc.Api.isSimulationError(simulation) || !simulation.result) {
    throw simulationFailure(rpc.Api.isSimulationError(simulation) ? simulation.error : "");
  }
  return scValToNative(simulation.result.retval) as unknown;
}

const treeKey = xdr.LedgerKey.contractData(
  new xdr.LedgerKeyContractData({
    contract: new Address(contracts.pool).toScAddress(),
    key: nativeToScVal([TREE_KEY], { type: "symbol" }),
    durability: xdr.ContractDataDurability.persistent,
  }),
);

function decodeTree(entry: rpc.Api.LedgerEntryResult | undefined): Pick<PoolState, "nextIndex" | "root"> {
  if (entry?.val.type !== "contractData") throw new Malformed("Stellar RPC");
  const tree = scValToNative(entry.val.contractData.val) as Record<string, unknown>;
  const { next_index: nextIndex, root_slot: slot, roots } = tree;
  if (typeof nextIndex !== "number" || typeof slot !== "number" || !(roots instanceof Uint8Array)) throw new Malformed("Stellar RPC");
  const root = roots.subarray(slot * ROOT_BYTES, (slot + 1) * ROOT_BYTES);
  if (root.length !== ROOT_BYTES) throw new Malformed("Stellar RPC");
  return { nextIndex, root: toHex(root) };
}

export const poolState = (ask: Ask): Promise<PoolState> =>
  ask(async (server) => {
    const { entries, latestLedger } = await server.getLedgerEntries(treeKey);
    return { ledger: latestLedger, ...decodeTree(entries[0]) };
  });

const cursorLedger = (cursor: string): number => Number(BigInt(cursor.split("-")[0] ?? "0") >> LEDGER_SHIFT);

export async function eventsFromRpc(ask: Ask, fromLedger: number): Promise<PoolEvent[]> {
  const health = await ask((server) => server.getHealth());
  const filters: rpc.Api.EventFilter[] = [{ type: "contract", contractIds: [contracts.pool] }];
  const startLedger = Math.max(fromLedger, contracts.firstLedger, health.oldestLedger + 1);
  const events: PoolEvent[] = [];
  let request: rpc.Api.GetEventsRequest = { filters, startLedger, limit: EVENTS_PER_PAGE };
  for (let index = 0; index < MAXIMUM_PAGES; index += 1) {
    const wanted = request;
    const { page, decoded } = await ask(async (server) => {
      const page = await server.getEvents(wanted);
      return { page, decoded: page.events.map(decodeEvent).filter((event) => event !== undefined) };
    });
    events.push(...decoded);
    if (page.events.length < EVENTS_PER_PAGE && cursorLedger(page.cursor) >= page.latestLedger) return events;
    request = { filters, cursor: page.cursor, limit: EVENTS_PER_PAGE };
  }
  throw new Error("Stellar RPC returned too many pages of events.");
}

export const publicBalance = (owner: string, asset: Asset): Promise<bigint> =>
  onOneServer(async (ask) => (await view(ask, asset.contract, "balance", new Address(owner).toScVal())) as bigint);

const path = (sold: number, bought: number): string[] => [assetById(sold).contract, assetById(bought).contract];

export const swapRoute = (sold: number, bought: number): string =>
  path(sold, bought)
    .map((contract) => {
      const identifier = StrKey.decodeContract(contract);
      if (identifier.length !== HOP_BYTES) throw new Error("the route has a malformed contract address");
      return toHex(identifier);
    })
    .join("");

export interface PriceQuote {
  readonly output: bigint;
  readonly priceImpact: number;
}

async function amountOut(ask: Ask, sold: number, bought: number, amount: bigint): Promise<bigint> {
  const hops = nativeToScVal(path(sold, bought).map((contract) => new Address(contract)));
  const amounts = (await view(ask, contracts.router, "router_get_amounts_out", nativeToScVal(amount, { type: "i128" }), hops)) as bigint[];
  return amounts.at(-1) ?? 0n;
}

export async function quoteSwap(sold: number, bought: number, amount: bigint): Promise<PriceQuote> {
  const reference = 10n ** BigInt(assetById(sold).decimals) / REFERENCE_DIVISOR;
  const [output, referenceOutput] = await onOneServer((ask) =>
    Promise.all([amountOut(ask, sold, bought, amount), amountOut(ask, sold, bought, reference)]),
  );
  const ratio = Number(output) / Number(amount) / (Number(referenceOutput) / Number(reference));
  return { output, priceImpact: Math.max(0, 1 - ratio) };
}

const accountKey = (owner: string): xdr.LedgerKey =>
  xdr.LedgerKey.account(new xdr.LedgerKeyAccount({ accountId: Keypair.fromPublicKey(owner).xdrPublicKey() }));

export interface AccountState {
  readonly balance: bigint;
  readonly reserve: bigint;
}

export async function accountState(owner: string): Promise<AccountState | undefined> {
  const { entries } = await onOneServer((ask) => ask((server) => server.getLedgerEntries(accountKey(owner))));
  const entry = entries[0]?.val;
  if (entry?.type !== "account") return undefined;
  const { balance, numSubEntries } = entry.account;
  return { balance: BigInt(balance), reserve: BASE_RESERVE * (ACCOUNT_RESERVES + BigInt(numSubEntries)) };
}

async function readAccount(ask: Ask, owner: string): Promise<Account> {
  const key = accountKey(owner);
  const { entries } = await ask((server) => server.getLedgerEntries(key));
  const entry = entries[0]?.val;
  if (entry?.type !== "account") throw new NotLanded("This Stellar account does not exist on testnet yet. Fund it with test XLM first.");
  return new Account(owner, entry.account.seqNum.toString());
}

export const buildDeposit = (owner: string, call: DepositCall): Promise<PreparedTransaction> => onOneServer((ask) => depositFrom(ask, owner, call));

async function depositFrom(ask: Ask, owner: string, call: DepositCall): Promise<PreparedTransaction> {
  const account = await readAccount(ask, owner);
  const raw = new TransactionBuilder(account, { fee: INCLUSION_FEE, networkPassphrase: network.passphrase })
    .addOperation(
      new Contract(contracts.pool).call(
        "deposit",
        new Address(owner).toScVal(),
        nativeToScVal(call.asset, { type: "u32" }),
        nativeToScVal(BigInt(call.amount), { type: "u64" }),
        xdr.ScVal.scvBytes(Uint8Array.from(call.inner.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16))),
      ),
    )
    .setTimeout(DEPOSIT_TIMEOUT_SECONDS)
    .build();
  const simulation = await ask((server) => server.simulateTransaction(raw));
  if (!rpc.Api.isSimulationSuccess(simulation)) throw simulationFailure(rpc.Api.isSimulationError(simulation) ? simulation.error : "");
  const transaction = rpc.assembleTransaction(raw, simulation).build();
  return { transaction, networkFee: BigInt(transaction.fee) };
}

export async function hasFailed(hash: string): Promise<boolean> {
  const answer = await onOneServer((ask) => ask((server) => server._getTransaction(hash))).catch(() => undefined);
  return answer?.status === rpc.Api.GetTransactionStatus.FAILED;
}

export class Delivery {
  readonly hash: string;
  readonly #signed: Transaction;
  #mayHaveLanded = false;
  #isAccepted = false;

  constructor(prepared: Transaction, signedXdr: string) {
    this.#signed = TransactionBuilder.fromXDR(signedXdr, network.passphrase) as Transaction;
    this.hash = toHex(prepared.hash());
    if (toHex(this.#signed.hash()) !== this.hash) throw new NotLanded("The wallet returned a different transaction. Nothing was sent.");
  }

  async send(): Promise<void> {
    if (this.#isAccepted) return;
    const status = await onOneServer((ask) => this.#offer(ask)).catch((error: unknown) => {
      if (!isOutage(error)) throw error;
    });
    if (status === "PENDING" || status === "DUPLICATE") this.#isAccepted = true;
    if (this.#mayHaveLanded) return;
    if (status === "ERROR") throw new NotLanded("The network refused the signed transaction. Nothing was moved.");
    if (status === "TRY_AGAIN_LATER") throw new NotLanded("The network is busy. Nothing was sent, try again shortly.");
  }

  async checkFailure(): Promise<void> {
    if (await hasFailed(this.hash)) throw new NotLanded("The transaction failed on the network. Nothing was moved.");
  }

  async #offer(ask: Ask): Promise<rpc.Api.SendTransactionStatus> {
    try {
      return (await ask((server) => server.sendTransaction(this.#signed), 1)).status;
    } catch (error) {
      this.#mayHaveLanded = true;
      throw error;
    }
  }
}

export const isStellarAddress = (text: string): boolean => StrKey.isValidEd25519PublicKey(text) || StrKey.isValidContract(text);

export const isUserAccount = (text: string): boolean => StrKey.isValidEd25519PublicKey(text);
