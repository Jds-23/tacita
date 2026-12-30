import type { Outcome } from "../../../connect/src/protocol";
import { messageOf } from "../errors";
import type { Session } from "../session";
import type { SigningApi } from "./api";
import { DECLINED, failureOf } from "./outcomes";
import { Borrower, InvalidRequest } from "./signer";
import type { OpenRequest, RemotePhase, RemoteSource, RemoteState } from "./source";
import { Store } from "./store";

const MAXIMUM_HISTORY = 50;
const LOCKED = "The wallet was locked.";
const NOTHING_SIGNED = "Nothing was shared or signed.";
const MAY_KNOW = "The app may already know this account.";
const NOT_LOADED = "WalletConnect could not be loaded. Check your internet connection and try again.";

export type Event = "Connected" | "Approved" | "Declined" | "Failed" | "Ran out of time" | "Cancelled" | "Disconnected";

export interface HistoryEntry {
  readonly id: number;
  readonly at: number;
  readonly event: Event;
  readonly origin: string;
  readonly text: string;
}

export interface Parted {
  readonly address: string;
  readonly origin: string;
  readonly reason: string;
}

export interface ConnectionState {
  readonly remote: RemoteState;
  readonly signer: SigningApi | undefined;
  readonly address: string | undefined;
  readonly created: string | undefined;
  readonly parted: Parted | undefined;
  readonly used: ReadonlyMap<string, string>;
  readonly history: readonly HistoryEntry[];
}

const EMPTY: ConnectionState = {
  remote: { asker: undefined, open: undefined, phase: { kind: "idle", problem: undefined, isLate: false } },
  signer: undefined,
  address: undefined,
  created: undefined,
  parted: undefined,
  used: new Map(),
  history: [],
};

export class Connection extends Store<ConnectionState> {
  readonly #session: Session;
  #remote: RemoteSource | undefined;
  #borrower: Borrower | undefined;
  #creating: Promise<string> | undefined;
  #settled: string | undefined;
  #nextEntry = 0;

  constructor(session: Session) {
    super(EMPTY);
    this.#session = session;
    session.subscribe(() => {
      if (session.state().phase !== "open") this.#reset();
    });
  }

  async pair(link: string): Promise<void> {
    this.#change({ parted: undefined });
    const remote = await this.#load();
    if (this.#isWalletOpen()) await remote.pair(link);
  }

  disconnect(): void {
    this.#remote?.close();
  }

  forgetParted(): void {
    this.#change({ parted: undefined });
  }

  createAccount(): Promise<string> {
    this.#creating ??= this.#createAccount().finally(() => (this.#creating = undefined));
    return this.#creating;
  }

  async connect(id: string, address: string): Promise<void> {
    if (this.#borrower || !this.#isOpen(id)) return;
    const borrower = new Borrower();
    this.#borrower = borrower;
    try {
      await borrower.borrow(this.#session.worker, address);
    } catch (error) {
      if (this.#borrower === borrower) this.#release("The account could not be opened.");
      throw error;
    }
    if (this.#borrower !== borrower) return;
    if (!this.#isOpen(id)) return this.#release("The request is gone.");
    const origin = this.state().remote.asker?.origin ?? "";
    this.#change({ signer: borrower, address, created: undefined, used: new Map([...this.state().used, [address, origin]]) });
    this.#answer(id, { kind: "connected", address });
  }

  sign(id: string, xdr: string, address: string, text: string): void {
    if (!this.#isOpen(id)) return;
    this.#record("Approved", text);
    this.#answer(id, { kind: "signed", xdr, address });
  }

  decline(id: string): void {
    if (!this.#isOpen(id)) return;
    this.#record("Declined", this.state().remote.open?.request.kind === "connect" ? "Connecting to this app" : "A request to sign");
    this.#answer(id, DECLINED);
  }

  fail(id: string, error: unknown): void {
    if (!this.#isOpen(id)) return;
    this.#record("Failed", `Nothing was signed. ${messageOf(error)}`);
    this.#answer(id, failureOf(error));
  }

  async #createAccount(): Promise<string> {
    const snapshot = await this.#session.worker.call("addAccount");
    this.#session.adopt(snapshot);
    const added = snapshot.accounts.at(-1);
    if (!added) throw new Error("The new account could not be read.");
    this.#change({ created: added.address });
    return added.address;
  }

  async #load(): Promise<RemoteSource> {
    if (this.#remote) return this.#remote;
    const { createRemote } = await import("./remote").catch(() => {
      throw new Error(NOT_LOADED);
    });
    if (!this.#remote) {
      const remote = createRemote();
      this.#remote = remote;
      remote.subscribe(() => this.#follow(remote.state()));
    }
    return this.#remote;
  }

  #follow(remote: RemoteState): void {
    const { remote: before, address } = this.state();
    const { open, phase, asker } = remote;
    this.#change({ remote });
    if (before.open && before.open.id !== open?.id && this.#settled !== before.open.id) this.#recordDropped(before, phase);
    if (phase.kind === "linked" && before.phase.kind !== "linked" && address !== undefined && asker) this.#record("Connected", address);
    if (phase.kind === "idle" || phase.kind === "ended") this.#part(before, phase.kind === "ended" ? phase.reason : phase.problem);
    if (open && open.id !== before.open?.id) this.#check(open);
  }

  #recordDropped({ asker }: RemoteState, phase: RemotePhase): void {
    if (phase.kind === "linked" || (phase.kind === "idle" && phase.isLate)) return this.#record("Ran out of time", NOTHING_SIGNED, asker?.origin);
    const reason = phase.kind === "ended" ? phase.reason : phase.kind === "idle" ? phase.problem : undefined;
    this.#record("Cancelled", `${reason ?? "You disconnected while a request was open."} ${NOTHING_SIGNED}`, asker?.origin);
  }

  #part({ asker, phase }: RemoteState, problem: string | undefined): void {
    const { address, created } = this.state();
    const cause = problem ?? (address === undefined ? "This app was not connected." : "You ended the connection.");
    const reason = address !== undefined && phase.kind !== "linked" ? `${cause} ${MAY_KNOW}` : cause;
    this.#release(reason);
    const left = address ?? created;
    if (left === undefined || !asker) return;
    this.#change({ parted: { address: left, origin: asker.origin, reason } });
    if (address !== undefined) this.#record("Disconnected", reason, asker.origin);
  }

  #check({ id, request }: OpenRequest): void {
    if (request.kind === "connect") return;
    this.state().signer?.review(request).catch((error: unknown) => {
      if (error instanceof InvalidRequest) this.fail(id, error);
    });
  }

  #answer(id: string, outcome: Outcome): void {
    this.#settled = id;
    this.#remote?.answer(id, outcome);
  }

  #release(reason: string): void {
    const borrower = this.#borrower;
    if (!borrower) return;
    this.#borrower = undefined;
    borrower.close(reason);
    if (this.#isWalletOpen()) void this.#session.worker.call("endLoan").catch(() => undefined);
    this.#change({ signer: undefined, address: undefined });
  }

  #reset(): void {
    if (this.state() === EMPTY) return;
    this.#release(LOCKED);
    this.#remote?.close();
    this.set(EMPTY);
  }

  #record(event: Event, text: string, origin = this.state().remote.asker?.origin ?? ""): void {
    const entry = { id: this.#nextEntry, at: Date.now(), event, origin, text };
    this.#nextEntry += 1;
    this.#change({ history: [entry, ...this.state().history].slice(0, MAXIMUM_HISTORY) });
  }

  #isOpen(id: string): boolean {
    return this.state().remote.open?.id === id;
  }

  #isWalletOpen(): boolean {
    return this.#session.state().phase === "open";
  }

  #change(changes: Partial<ConnectionState>): void {
    this.set({ ...this.state(), ...changes });
  }
}
