import type { Balance, Batch, Funding, HistoryEntry, PoolEvent, PreparedDeposit, SpendCall, Terms } from "../wasm/client_wasm.js";

export type PublicEvent = PoolEvent extends infer Event ? (Event extends PoolEvent ? Omit<Event, "envelopes"> : never) : never;

export interface FaucetRequest {
  readonly account: string;
  readonly asset: number;
  readonly units: string;
  readonly inner: string;
  readonly expiryLedger: number;
}

export interface DisposableAccount {
  readonly index: number;
  readonly address: string;
}

export interface Snapshot {
  readonly address: string;
  readonly addressId: string;
  readonly ledger: number;
  readonly nextIndex: number;
  readonly balances: Balance[];
  readonly history: HistoryEntry[];
  readonly events: PublicEvent[];
  readonly crowd: Record<number, number>;
  readonly reservedUntil: number | undefined;
  readonly faucetRequest: FaucetRequest | undefined;
  readonly accounts: readonly DisposableAccount[];
  readonly publicAddress: string;
}

export type SpendRequest =
  | { readonly kind: "transfer"; readonly asset: number; readonly units: string; readonly recipient: string; readonly memo: string }
  | { readonly kind: "merge"; readonly asset: number; readonly units: string }
  | { readonly kind: "withdraw"; readonly asset: number; readonly units: string; readonly recipient: string }
  | {
      readonly kind: "swap";
      readonly asset: number;
      readonly units: string;
      readonly assetOut: number;
      readonly minimumOut: string;
      readonly route: string;
    };

export type ProvingStage = "build" | "prove" | "check";

export interface Proved {
  readonly call: SpendCall;
  readonly proofBytes: number;
  readonly milliseconds: Record<ProvingStage, number>;
}

export interface WalletApi {
  hasVault(): Promise<boolean>;
  newSeed(): Promise<string>;
  create(seed: string, passphrase: string): Promise<Snapshot>;
  unlock(passphrase: string): Promise<Snapshot>;
  revealSeed(passphrase: string): Promise<string>;
  erase(): Promise<void>;
  apply(batch: Batch): Promise<Snapshot>;
  funding(asset: number, units: string): Promise<Funding>;
  addressId(address: string): Promise<string>;
  prepareDeposit(asset: number, units: string): Promise<PreparedDeposit>;
  reserveDeposit(counter: number, expiryLedger: number): Promise<void>;
  requestFaucet(account: string, asset: number, units: string, expiryLedger: number): Promise<Snapshot>;
  prove(request: SpendRequest, terms: Terms): Promise<Proved>;
  reserve(nullifiers: string[], expiryLedger: number): Promise<Snapshot>;
  addAccount(): Promise<Snapshot>;
  signAsAccount(address: string, envelope: string): Promise<string>;
  revealAccount(address: string, passphrase: string): Promise<string>;
  signPublicDeposit(envelope: string): Promise<string>;
  revealPublicAccount(passphrase: string): Promise<string>;
  startLoan(address: string, port: MessagePort): Promise<void>;
  endLoan(): Promise<void>;
}

export type Method = keyof WalletApi;

export interface WorkerRequest {
  readonly id: number;
  readonly method: Method;
  readonly parameters: unknown[];
}

export type WorkerResponse =
  | { readonly id: number; readonly kind: "done"; readonly value: unknown }
  | { readonly id: number; readonly kind: "stage"; readonly stage: ProvingStage }
  | { readonly id: number; readonly kind: "failed"; readonly message: string };
