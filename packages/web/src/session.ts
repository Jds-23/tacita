import { eventsFromIndexer } from "./chain/indexer";
import { eventsFromRpc, latestLedger, pause, poolState } from "./chain/stellar";
import { Malformed, Refused, Unreachable, messageOf } from "./errors";
import type { PoolEvent } from "./wasm/client_wasm.js";
import { WalletWorker } from "./wallet/client";
import type { Snapshot } from "./wallet/protocol";

const SYNC_ATTEMPTS = 6;
const SYNC_PAUSE_MILLISECONDS = 1_500;
const REFRESH_MILLISECONDS = 12_000;
const IDLE_LOCK_MILLISECONDS = 15 * 60_000;

export type EventSource = "indexer" | "Stellar RPC";

export type SyncState =
  | { readonly kind: "waiting" }
  | { readonly kind: "working" }
  | { readonly kind: "current"; readonly source: EventSource | undefined }
  | { readonly kind: "failed"; readonly message: string };

export type State =
  | { readonly phase: "loading" }
  | { readonly phase: "failed"; readonly message: string }
  | { readonly phase: "absent" }
  | { readonly phase: "locked" }
  | { readonly phase: "open"; readonly snapshot: Snapshot; readonly sync: SyncState };

const isIndexerProblem = (error: unknown): boolean =>
  error instanceof Refused || error instanceof Malformed || (error instanceof Unreachable && error.service === "indexer");

export class Session {
  #state: State = { phase: "loading" };
  #worker = new WalletWorker();
  #running: Promise<Snapshot> | undefined;
  #refreshTimer: ReturnType<typeof setInterval> | undefined;
  #lastActivity = Date.now();
  #lastSource: EventSource | undefined;
  readonly #listeners = new Set<() => void>();

  constructor() {
    void this.#detect();
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  readonly state = (): State => this.#state;

  get worker(): WalletWorker {
    return this.#worker;
  }

  newSeed(): Promise<string> {
    return this.#worker.call("newSeed");
  }

  async create(seed: string, passphrase: string): Promise<void> {
    this.#open(await this.#worker.call("create", seed, passphrase));
    void navigator.storage?.persist?.();
  }

  async unlock(passphrase: string): Promise<void> {
    this.#open(await this.#worker.call("unlock", passphrase));
  }

  lock(): void {
    clearInterval(this.#refreshTimer);
    this.#running = undefined;
    this.#worker.close("The wallet was locked.");
    this.#worker = new WalletWorker();
    this.#set({ phase: "locked" });
  }

  async erase(): Promise<void> {
    await this.#worker.call("erase");
    this.lock();
    this.#set({ phase: "absent" });
  }

  touch(): void {
    this.#lastActivity = Date.now();
  }

  adopt(snapshot: Snapshot): void {
    if (this.#state.phase === "open") this.#set({ ...this.#state, snapshot });
  }

  sync(): Promise<Snapshot> {
    this.#running ??= this.#sync().finally(() => (this.#running = undefined));
    return this.#running;
  }

  async #detect(): Promise<void> {
    try {
      this.#set({ phase: (await this.#worker.call("hasVault")) ? "locked" : "absent" });
    } catch (error) {
      this.#set({ phase: "failed", message: messageOf(error) });
    }
  }

  #open(snapshot: Snapshot): void {
    this.touch();
    this.#set({ phase: "open", snapshot, sync: { kind: "waiting" } });
    this.#refresh();
    this.#refreshTimer = setInterval(() => this.#refresh(), REFRESH_MILLISECONDS);
  }

  #refresh(): void {
    if (Date.now() - this.#lastActivity > IDLE_LOCK_MILLISECONDS) this.lock();
    else if (document.visibilityState === "visible") void this.sync().catch(() => undefined);
  }

  async #sync(): Promise<Snapshot> {
    this.#setSync({ kind: "working" });
    try {
      const snapshot = await this.#download();
      this.adopt(snapshot);
      this.#setSync({ kind: "current", source: this.#lastSource });
      return snapshot;
    } catch (error) {
      this.#setSync({ kind: "failed", message: messageOf(error) });
      throw error;
    }
  }

  async #download(): Promise<Snapshot> {
    let source: EventSource = "indexer";
    let failure: unknown;
    for (let attempt = 0; attempt < SYNC_ATTEMPTS; attempt += 1) {
      if (attempt > 0) await pause(SYNC_PAUSE_MILLISECONDS);
      if (attempt === SYNC_ATTEMPTS / 2) source = "Stellar RPC";
      const known = this.#snapshot();
      const chain = await poolState();
      const ledger = Math.max(chain.ledger, known.ledger, await latestLedger());
      let events: PoolEvent[] = [];
      if (chain.nextIndex !== known.nextIndex) {
        try {
          events = source === "indexer" ? await eventsFromIndexer(known.nextIndex) : await eventsFromRpc(known.ledger);
        } catch (error) {
          if (source !== "indexer" || !isIndexerProblem(error)) throw error;
          source = "Stellar RPC";
          events = await eventsFromRpc(known.ledger);
        }
      }
      const unseen = events.filter((event) => event.first_leaf >= known.nextIndex && event.ledger <= ledger);
      const batch = { events: unseen, next_index: chain.nextIndex, root: chain.root, ledger };
      try {
        const snapshot = await this.#worker.call("apply", batch);
        if (unseen.length > 0) this.#lastSource = source;
        return snapshot;
      } catch (error) {
        failure = error;
      }
    }
    throw new Error(`The downloaded history does not match the pool on chain: ${messageOf(failure)}.`);
  }

  #snapshot(): Snapshot {
    if (this.#state.phase !== "open") throw new Error("The wallet is locked.");
    return this.#state.snapshot;
  }

  #setSync(sync: SyncState): void {
    if (this.#state.phase === "open") this.#set({ ...this.#state, sync });
  }

  #set(state: State): void {
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }
}
