import { assets, contracts, poolConfig } from "../config";
import init, {
  Accounts,
  type Batch,
  type DepositCall,
  type FailureCode,
  type Pending,
  type SpendCall,
  type Terms,
  type UnprovenSpend,
  Wallet,
  addressId,
  generateSeed,
} from "../wasm/client_wasm.js";
import { ACCOUNTS_RECORD, AccountBook } from "./accounts";
import { PublicAccount } from "./publicAccount";
import type { FaucetRequest, ProvingStage, PublicEvent, Snapshot, SpendRequest, WalletApi, WorkerRequest, WorkerResponse } from "./protocol";
import { endLoan, startLoan } from "./loan";
import { eraseRecords, readRecord, writeRecord } from "./storage";
import { type Sealed, VAULT_RECORD, type Vault, createVault, openVault, seal, unseal } from "./vault";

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
  readonly accounts: AccountBook;
  readonly publicAccount: PublicAccount;
  preparedDeposit: DepositCall | undefined;
  chain: Batch | undefined;
  faucetRequest: FaucetRequest | undefined;
}

const scope = globalThis as unknown as WorkerScope;
const ready = init();
let session: Session | undefined;
let newestSeed: string | undefined;
let provedCall: SpendCall | undefined;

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

const paidAccounts = (): ReadonlySet<string> =>
  new Set((current().chain?.events ?? []).flatMap((event) => (event.operation === "withdraw" ? [event.recipient] : [])));

async function saveAccounts(): Promise<void> {
  const { accounts, key } = current();
  await writeRecord(ACCOUNTS_RECORD, await seal(key, ACCOUNTS_RECORD, String(accounts.count)));
}

async function savedAccounts(key: CryptoKey): Promise<number> {
  const saved = await readRecord<Sealed>(ACCOUNTS_RECORD);
  return saved ? Number(await unseal(key, ACCOUNTS_RECORD, saved)) : 0;
}

async function lendAccount(address: string, port: MessagePort): Promise<void> {
  const { accounts, key: vaultKey } = current();
  const { index, key } = accounts.key(address);
  const count = await savedAccounts(vaultKey).catch(() => 0);
  if (index >= count) throw new Error("the wallet in this browser has changed, unlock it again");
  await startLoan(new Uint8Array(key), port);
  key.fill(0);
}

async function discoverAccounts(): Promise<void> {
  if (current().accounts.discover(paidAccounts())) await saveAccounts();
}

function snapshot(): Snapshot {
  const { wallet, chain, accounts, publicAccount } = current();
  const { spends, hold } = wallet.pending;
  const expiries = [...spends.map((spend) => spend.expiry_ledger), ...(hold.kind === "until" ? [hold.ledger] : [])];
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
    accounts: accounts.list(),
    publicAddress: publicAccount.address,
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

async function openSession(seed: string, key: CryptoKey, isNew = false): Promise<Snapshot> {
  const wallet = Wallet.fromSeed(poolConfig, seed);
  await claimWallet();
  const root = Accounts.fromSeed(poolConfig, seed);
  const accounts = new AccountBook(root, await savedAccounts(key));
  const publicAccount = new PublicAccount(root);
  session = { wallet, key, accounts, publicAccount, preparedDeposit: undefined, chain: undefined, faucetRequest: undefined };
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
  const restored = pending && (JSON.parse(await unseal(key, PENDING_RECORD, pending)) as Partial<Pending>);
  if (restored) wallet.restorePending(restored as Pending);
  if (!isNew && !restored?.spends) wallet.markRestored();
  await savePending();
  const request = await readRecord<Sealed>(FAUCET_RECORD);
  if (request) session.faucetRequest = JSON.parse(await unseal(key, FAUCET_RECORD, request)) as FaucetRequest;
  await discoverAccounts();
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
  newSeed: async () => (newestSeed = generateSeed()),
  create: async (seed, passphrase) => {
    if (await readRecord(VAULT_RECORD)) throw new Error("this browser already holds a wallet");
    const text = seed.trim();
    Wallet.fromSeed(poolConfig, text).free();
    const { vault, key } = await createVault(text, passphrase);
    await writeRecord(VAULT_RECORD, vault);
    return openSession(text, key, text === newestSeed);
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
    await discoverAccounts();
    return snapshot();
  },
  funding: async (asset, units) => current().wallet.funding(asset, units),
  addressId: async (address) => addressId(poolConfig, address),
  prepareDeposit: async (asset, units) => {
    const opened = current();
    const prepared = opened.wallet.prepareDeposit(asset, units);
    opened.preparedDeposit = prepared.call;
    return prepared;
  },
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
    provedCall = call;
    return { call, proofBytes: call.spend.proof.length / 2, milliseconds };
  },
  reserve: async (nullifiers) => {
    if (!provedCall || provedCall.spend.nullifiers.join() !== nullifiers.join()) throw new Error("only the newest proof can be reserved");
    current().wallet.reserveSpend(provedCall);
    await savePending();
    return snapshot();
  },
  addAccount: async () => {
    current().accounts.add(paidAccounts());
    await saveAccounts();
    return snapshot();
  },
  signAsAccount: async (address, envelope) => current().accounts.sign(address, envelope),
  revealAccount: async (address, passphrase) => {
    await openVault(await storedVault(), passphrase);
    return current().accounts.secret(address);
  },
  signPublicDeposit: async (envelope) => {
    const { publicAccount, preparedDeposit } = current();
    if (!preparedDeposit) throw new Error("only the newest reviewed deposit can be signed");
    const signed = publicAccount.signDeposit(envelope, preparedDeposit);
    current().preparedDeposit = undefined;
    return signed;
  },
  revealPublicAccount: async (passphrase) => {
    await openVault(await storedVault(), passphrase);
    return current().publicAccount.secret();
  },
  startLoan: lendAccount,
  endLoan: async () => endLoan(),
});

const EXPLANATIONS: Partial<Record<string, string>> = {
  unresolved: "an earlier transaction was sent and may still land. You can start another one once it has landed or expired, which takes at most 12 minutes",
  restored: "this wallet was restored, so a transaction it does not know may still land. You can spend again about 12 minutes after the restore",
} satisfies Partial<Record<FailureCode, string>>;

function explain(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  return EXPLANATIONS[(error as { code?: string }).code ?? ""] ?? error.message;
}

async function answer({ id, method, parameters }: WorkerRequest): Promise<WorkerResponse> {
  try {
    await ready;
    const enter = (stage: ProvingStage): void => scope.postMessage({ id, kind: "stage", stage } satisfies WorkerResponse);
    const handler = handlers(enter)[method] as (...values: unknown[]) => Promise<unknown>;
    return { id, kind: "done", value: await handler(...parameters) };
  } catch (error) {
    return { id, kind: "failed", message: explain(error) };
  }
}

let queue = Promise.resolve();
scope.onmessage = ({ data }: MessageEvent<WorkerRequest>) => {
  queue = queue.then(async () => scope.postMessage(await answer(data)));
};

