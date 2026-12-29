import { messageOf } from "../errors";
import type { SignRequest } from "../../../connect/src/protocol";
import type { DisposableAccount } from "../wallet/protocol";
import { Signer } from "./signer";
import { Store } from "./store";

const IDLE_LOCK_MILLISECONDS = 15 * 60_000;
const IDLE_CHECK_MILLISECONDS = 10_000;
const ACTIVITY_EVENTS = ["pointerdown", "keydown"] as const;

export type AccessState =
  | { readonly phase: "loading" }
  | { readonly phase: "failed"; readonly message: string }
  | { readonly phase: "absent" }
  | { readonly phase: "locked" }
  | { readonly phase: "open"; readonly signer: Signer; readonly accounts: readonly DisposableAccount[] };

export class Access extends Store<AccessState> {
  #signer = new Signer();
  #lastActivity = Date.now();

  constructor() {
    super({ phase: "loading" });
    for (const name of ACTIVITY_EVENTS) window.addEventListener(name, () => (this.#lastActivity = Date.now()), { passive: true });
    setInterval(() => this.#lockWhenIdle(), IDLE_CHECK_MILLISECONDS);
    void this.#detect();
  }

  async unlock(passphrase: string): Promise<void> {
    const signer = this.#signer;
    const accounts = await signer.unlock(passphrase);
    this.#lastActivity = Date.now();
    if (signer === this.#signer) this.set({ phase: "open", signer, accounts });
  }

  lock(): void {
    this.#renew("The wallet was locked.");
    this.set({ phase: "locked" });
  }

  isCurrent(signer: Signer): boolean {
    return signer === this.#signer;
  }

  async retry(): Promise<void> {
    this.#renew("The wallet is being read again.");
    await this.#detect();
  }

  check(request: SignRequest): Promise<unknown> {
    return this.#signer.review(request);
  }

  async confirm(address: string): Promise<boolean> {
    try {
      await this.reloadAccounts();
    } catch {
      this.lock();
    }
    const state = this.state();
    return state.phase === "open" && state.accounts.some((account) => account.address === address);
  }

  async reloadAccounts(): Promise<void> {
    const signer = this.#signer;
    const accounts = await signer.accounts();
    if (signer === this.#signer && this.state().phase === "open") this.set({ phase: "open", signer, accounts });
  }

  #renew(reason: string): void {
    this.#signer.close(reason);
    this.#signer = new Signer();
  }

  #lockWhenIdle(): void {
    if (this.state().phase === "open" && Date.now() - this.#lastActivity > IDLE_LOCK_MILLISECONDS) this.lock();
  }

  async #detect(): Promise<void> {
    const signer = this.#signer;
    try {
      const hasWallet = await signer.hasWallet();
      if (signer === this.#signer) this.set({ phase: hasWallet ? "locked" : "absent" });
    } catch (error) {
      if (signer === this.#signer) this.set({ phase: "failed", message: messageOf(error) });
    }
  }
}
