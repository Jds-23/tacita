import { assets, contracts, poolConfig } from "../config";
import init, {
  type Batch,
  type Pending,
  type SpendCall,
  type Terms,
  type UnprovenSpend,
  Wallet,
  addressId,
  generateSeed,
} from "../wasm/client_wasm.js";
import type { FaucetRequest, ProvingStage, PublicEvent, Snapshot, SpendRequest, WalletApi, WorkerRequest, WorkerResponse } from "./protocol";
import { eraseRecords, readRecord, writeRecord } from "./storage";
import { type Sealed, type Vault, createVault, openVault, seal, unseal } from "./vault";

const VAULT_RECORD = "vault";
const CHAIN_RECORD = `chain/${contracts.pool}`;
const PENDING_RECORD = `pending/${contracts.pool}`;
const FAUCET_RECORD = `faucet/${contracts.pool}`;
const LOCK_NAME = "open-wallet";

interface WorkerScope {
  onmessage: ((event: MessageEvent<WorkerRequest>) => void) | null;
  postMessage(message: WorkerResponse): void;
}

interface Session {
  readonly wallet: Wallet;
  readonly key: CryptoKey;
  chain: Batch | undefined;
  faucetRequest: FaucetRequest | undefined;
}

const scope = globalThis as unknown as WorkerScope;
const ready = init();
let session: Session | undefined;

function current(): Session {
  if (!session) throw new Error("the wallet is locked");
  return session;
}

function withoutEnvelopes(event: Batch["events"][number]): PublicEvent {
  if (event.operation !== "transfer") return event;
  const { envelopes: _, ...rest } = event;
  return rest;
}

function openFaucetRequest(): FaucetRequest | undefined {
  const { wallet, chain, faucetRequest } = current();
  if (!faucetRequest || wallet.ledger > faucetRequest.expiryLedger) return undefined;
  const hasLanded = chain?.events.some((event) => event.operation === "deposit" && event.inner === faucetRequest.inner);
  return hasLanded ? undefined : faucetRequest;
}

function snapshot(): Snapshot {
  const { wallet, chain } = current();
  const expiries = wallet.pending.notes.map(([, expiryLedger]) => expiryLedger);
  return {
    address: wallet.address,
    addressId: wallet.addressId,
    ledger: wallet.ledger,
    nextIndex: wallet.nextIndex,
    balances: wallet.balances(),
    history: wallet.history(),
    events: (chain?.events ?? []).map(withoutEnvelopes),
    crowd: Object.fromEntries(assets.map(({ id }) => [id, wallet.anonymityUpperBound(id)])),
    reservedUntil: expiries.length > 0 ? Math.max(...expiries) : undefined,
    faucetRequest: openFaucetRequest(),
  };
}

async function savePending(): Promise<void> {
  const { wallet, key } = current();
  await writeRecord(PENDING_RECORD, await seal(key, PENDING_RECORD, JSON.stringify(wallet.pending)));
}

async function claimWallet(): Promise<void> {
  const isClaimed = await new Promise<boolean>((resolve) => {
    void navigator.locks.request(LOCK_NAME, { ifAvailable: true }, (lock) => {
      resolve(lock !== null);
      return lock ? new Promise(() => {}) : undefined;
    });
  });
  if (!isClaimed) throw new Error("this wallet is already open in another tab, close it there first");
}

async function openSession(seed: string, key: CryptoKey): Promise<Snapshot> {
  const wallet = Wallet.fromSeed(poolConfig, seed);
  await claimWallet();
  session = { wallet, key, chain: undefined, faucetRequest: undefined };
  const chain = await readRecord<Batch>(CHAIN_RECORD);
  if (chain) {
    try {
      wallet.apply(chain);
      session.chain = chain;
    } catch (error) {
      console.warn("the stored chain copy is damaged and will be downloaded again", error);
    }
  }
  const pending = await readRecord<Sealed>(PENDING_RECORD);
  if (pending) wallet.restorePending(JSON.parse(await unseal(key, PENDING_RECORD, pending)) as Pending);
  const request = await readRecord<Sealed>(FAUCET_RECORD);
  if (request) session.faucetRequest = JSON.parse(await unseal(key, FAUCET_RECORD, request)) as FaucetRequest;
  return snapshot();
}

async function storedVault(): Promise<Vault> {
  const vault = await readRecord<Vault>(VAULT_RECORD);
  if (!vault) throw new Error("there is no wallet in this browser");
  return vault;
}

function prepare(wallet: Wallet, request: SpendRequest, terms: Terms): UnprovenSpend {
  switch (request.kind) {
    case "transfer":
      return wallet.prepareTransfer(request.recipient, request.asset, request.units, request.memo, terms);
    case "merge":
      return wallet.prepareConsolidation(request.asset, request.units, terms);
    case "withdraw":
      return wallet.prepareWithdraw(request.recipient, request.asset, request.units, terms);
    case "swap":
      return wallet.prepareSwap(
        { adapter: contracts.adapter, asset_out: request.assetOut, minimum_out: request.minimumOut, route: request.route },
        request.asset,
        request.units,
        terms,
      );
  }
}

const handlers = (enter: (stage: ProvingStage) => void): WalletApi => ({
  hasVault: async () => (await readRecord(VAULT_RECORD)) !== undefined,
  newSeed: async () => generateSeed(),
  create: async (seed, passphrase) => {
    if (await readRecord(VAULT_RECORD)) throw new Error("this browser already holds a wallet");
    const text = seed.trim();
    Wallet.fromSeed(poolConfig, text).free();
    const { vault, key } = await createVault(text, passphrase);
    await writeRecord(VAULT_RECORD, vault);
    return openSession(text, key);
  },
  unlock: async (passphrase) => {
    const { seed, key } = await openVault(await storedVault(), passphrase);
    return openSession(seed, key);
  },
  revealSeed: async (passphrase) => (await openVault(await storedVault(), passphrase)).seed,
  erase: eraseRecords,
  apply: async (batch) => {
    const { wallet, chain } = current();
    wallet.apply(batch);
    const merged = { ...batch, events: [...(chain?.events ?? []), ...batch.events] };
    current().chain = merged;
    await writeRecord(CHAIN_RECORD, merged);
    await savePending();
    return snapshot();
  },
  funding: async (asset, units) => current().wallet.funding(asset, units),
  addressId: async (address) => addressId(address),
  prepareDeposit: async (asset, units) => current().wallet.prepareDeposit(asset, units),
  reserveDeposit: async (counter, expiryLedger) => {
    current().wallet.reserveDeposit(counter, expiryLedger);
    await savePending();
  },
  requestFaucet: async (account, asset, units, expiryLedger) => {
    const opened = current();
    if (openFaucetRequest()) return snapshot();
    const { counter, call } = opened.wallet.prepareDeposit(asset, units);
    const request = { account, asset, units, inner: call.inner, expiryLedger };
    opened.wallet.reserveDeposit(counter, expiryLedger);
    await savePending();
    await writeRecord(FAUCET_RECORD, await seal(opened.key, FAUCET_RECORD, JSON.stringify(request)));
    opened.faucetRequest = request;
    return snapshot();
  },
  prove: async (request, terms) => {
    const { wallet } = current();
    const milliseconds: Record<ProvingStage, number> = { build: 0, prove: 0, check: 0 };
    const timed = <Value>(stage: ProvingStage, action: () => Value): Value => {
      enter(stage);
      const start = performance.now();
      const value = action();
      milliseconds[stage] = Math.round(performance.now() - start);
      return value;
    };
    const unproven = timed("build", () => prepare(wallet, request, terms));
    const call: SpendCall = timed("prove", () => unproven.prove());
    timed("check", () => wallet.verifyProof(call));
    return { call, proofBytes: call.spend.proof.length / 2, milliseconds };
  },
  reserve: async (nullifiers, expiryLedger) => {
    current().wallet.reserveNotes(nullifiers, expiryLedger);
    await savePending();
    return snapshot();
  },
});

async function answer({ id, method, parameters }: WorkerRequest): Promise<WorkerResponse> {
  try {
    await ready;
    const enter = (stage: ProvingStage): void => scope.postMessage({ id, kind: "stage", stage } satisfies WorkerResponse);
    const handler = handlers(enter)[method] as (...values: unknown[]) => Promise<unknown>;
    return { id, kind: "done", value: await handler(...parameters) };
  } catch (error) {
    return { id, kind: "failed", message: error instanceof Error ? error.message : String(error) };
  }
}

let queue = Promise.resolve();
scope.onmessage = ({ data }: MessageEvent<WorkerRequest>) => {
  queue = queue.then(async () => scope.postMessage(await answer(data)));
};

