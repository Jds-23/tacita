import { Account, Address, Contract, StrKey, type Transaction, TransactionBuilder, nativeToScVal, rpc, scValToNative, xdr } from "@stellar/stellar-sdk";
import { type Asset, assetById, contracts, endpoints, network } from "../config";
import { NotLanded, OutcomeUnknown, Unreachable } from "../errors";
import type { DepositCall, PoolEvent } from "../wasm/client_wasm.js";
import { decodeEvent, toHex } from "./events";

const VIEW_FEE = "100";
const INCLUSION_FEE = "10000";
const DEPOSIT_TIMEOUT_SECONDS = 180;
const EVENTS_PER_PAGE = 1_000;
const MAXIMUM_PAGES = 1_000;
const LEDGER_SHIFT = 32n;
const POLL_MILLISECONDS = 1_500;
const MAXIMUM_POLLS = 100;
const HOP_BYTES = 32;
const REFERENCE_DIVISOR = 10n;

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

const server = new rpc.Server(endpoints.rpc, { allowHttp: new URL(endpoints.rpc).protocol === "http:" });

export const pause = (milliseconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));

async function reach<Answer>(request: Promise<Answer>): Promise<Answer> {
  try {
    return await request;
  } catch (error) {
    console.warn(error);
    throw new Unreachable("Stellar RPC");
  }
}

function simulationFailure(error: string): Error {
  const code = /Error\(Contract, #(\d+)\)/.exec(error)?.[1];
  const reason = code === undefined ? undefined : POOL_ERRORS[Number(code)];
  return new NotLanded(`The network would reject this transaction${reason ? `: ${reason}` : ""}.`);
}

async function view(contract: string, name: string, ...values: xdr.ScVal[]): Promise<unknown> {
  const transaction = new TransactionBuilder(new Account(contracts.viewer, "0"), {
    fee: VIEW_FEE,
    networkPassphrase: network.passphrase,
  })
    .addOperation(new Contract(contract).call(name, ...values))
    .setTimeout(0)
    .build();
  const simulation = await reach(server.simulateTransaction(transaction));
  if (rpc.Api.isSimulationError(simulation) || !simulation.result) {
    throw simulationFailure(rpc.Api.isSimulationError(simulation) ? simulation.error : "");
  }
  return scValToNative(simulation.result.retval) as unknown;
}

export const latestLedger = async (): Promise<number> => (await reach(server.getLatestLedger())).sequence;

export async function poolState(): Promise<PoolState> {
  const ledger = await latestLedger();
  const [nextIndex, root] = await Promise.all([view(contracts.pool, "next_index"), view(contracts.pool, "root")]);
  return { ledger, nextIndex: nextIndex as number, root: toHex(root as Uint8Array) };
}

const cursorLedger = (cursor: string): number => Number(BigInt(cursor.split("-")[0] ?? "0") >> LEDGER_SHIFT);

export async function eventsFromRpc(fromLedger: number): Promise<PoolEvent[]> {
  const health = await reach(server.getHealth());
  const filters: rpc.Api.EventFilter[] = [{ type: "contract", contractIds: [contracts.pool] }];
  const startLedger = Math.max(fromLedger, contracts.firstLedger, health.oldestLedger + 1);
  const events: PoolEvent[] = [];
  let request: rpc.Api.GetEventsRequest = { filters, startLedger, limit: EVENTS_PER_PAGE };
  for (let index = 0; index < MAXIMUM_PAGES; index += 1) {
    const page: rpc.Api.GetEventsResponse = await reach(server.getEvents(request));
    events.push(...page.events.map(decodeEvent).filter((event) => event !== undefined));
    if (page.events.length < EVENTS_PER_PAGE && cursorLedger(page.cursor) >= page.latestLedger) return events;
    request = { filters, cursor: page.cursor, limit: EVENTS_PER_PAGE };
  }
  throw new Error("Stellar RPC returned too many pages of events.");
}

export async function publicBalance(owner: string, asset: Asset): Promise<bigint> {
  return (await view(asset.contract, "balance", new Address(owner).toScVal())) as bigint;
}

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

async function amountOut(sold: number, bought: number, amount: bigint): Promise<bigint> {
  const hops = nativeToScVal(path(sold, bought).map((contract) => new Address(contract)));
  const amounts = (await view(contracts.router, "router_get_amounts_out", nativeToScVal(amount, { type: "i128" }), hops)) as bigint[];
  return amounts.at(-1) ?? 0n;
}

export async function quoteSwap(sold: number, bought: number, amount: bigint): Promise<PriceQuote> {
  const reference = 10n ** BigInt(assetById(sold).decimals) / REFERENCE_DIVISOR;
  const [output, referenceOutput] = await Promise.all([amountOut(sold, bought, amount), amountOut(sold, bought, reference)]);
  const ratio = Number(output) / Number(amount) / (Number(referenceOutput) / Number(reference));
  return { output, priceImpact: Math.max(0, 1 - ratio) };
}

export async function buildDeposit(owner: string, call: DepositCall): Promise<PreparedTransaction> {
  await latestLedger();
  const account = await server.getAccount(owner).catch(() => {
    throw new NotLanded("This Stellar account does not exist on testnet yet. Fund it with test XLM first.");
  });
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
  const simulation = await reach(server.simulateTransaction(raw));
  if (!rpc.Api.isSimulationSuccess(simulation)) throw simulationFailure(rpc.Api.isSimulationError(simulation) ? simulation.error : "");
  const transaction = rpc.assembleTransaction(raw, simulation).build();
  return { transaction, networkFee: BigInt(transaction.fee) };
}

export async function sendSigned(prepared: Transaction, signedXdr: string, expiryLedger: number): Promise<string> {
  const signed = TransactionBuilder.fromXDR(signedXdr, network.passphrase) as Transaction;
  const hash = toHex(prepared.hash());
  if (toHex(signed.hash()) !== hash) throw new NotLanded("The wallet returned a different transaction. Nothing was sent.");
  const answer = await reach(server.sendTransaction(signed)).catch(() => {
    throw new OutcomeUnknown(expiryLedger, hash);
  });
  if (answer.status === "ERROR") throw new NotLanded("The network refused the signed transaction. Nothing was moved.");
  if (answer.status === "TRY_AGAIN_LATER") throw new NotLanded("The network is busy. Nothing was sent, try again shortly.");
  return hash;
}

export async function waitForTransaction(hash: string, expiryLedger: number): Promise<number> {
  for (let poll = 0; poll < MAXIMUM_POLLS; poll += 1) {
    const answer = await server._getTransaction(hash).catch(() => undefined);
    if (answer?.status === rpc.Api.GetTransactionStatus.SUCCESS) return answer.ledger ?? answer.latestLedger;
    if (answer?.status === rpc.Api.GetTransactionStatus.FAILED) {
      throw new NotLanded("The transaction failed on the network. Your notes are unspent and free again.");
    }
    if (answer && answer.latestLedger > expiryLedger) throw new NotLanded("The transaction expired before it was included. Nothing was moved.");
    await pause(POLL_MILLISECONDS);
  }
  throw new OutcomeUnknown(expiryLedger, hash);
}

export const isStellarAddress = (text: string): boolean => StrKey.isValidEd25519PublicKey(text) || StrKey.isValidContract(text);
