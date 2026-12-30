import type { SignRequest } from "../../../connect/src/protocol";
import type { WalletWorker } from "../wallet/client";
import type { DisposableAccount } from "../wallet/protocol";
import type { BorrowerApi, Review, SignerApi, SigningApi } from "./api";
import { InvalidRequest, type SignerRequest, type SignerResponse } from "./channel";

export { InvalidRequest };

interface Line {
  onmessage: ((event: MessageEvent<SignerResponse>) => void) | null;
  postMessage(message: SignerRequest): void;
}

interface Pending {
  readonly resolve: (value: never) => void;
  readonly reject: (error: Error) => void;
}

class Caller<Api extends SigningApi> implements SigningApi {
  readonly #line: Line;
  readonly #hangUp: () => void;
  readonly #pending = new Map<number, Pending>();
  #nextId = 0;
  #closedBecause: string | undefined;

  constructor(line: Line, hangUp: () => void) {
    this.#line = line;
    this.#hangUp = hangUp;
    this.#line.onmessage = ({ data }) => this.#receive(data);
  }

  review(request: SignRequest): Promise<Review> {
    return this.send("review", [request]) as Promise<Review>;
  }

  sign(request: SignRequest): Promise<string> {
    return this.send("sign", [request]) as Promise<string>;
  }

  close(reason: string): void {
    this.#closedBecause ??= reason;
    this.#hangUp();
    for (const { reject } of this.#pending.values()) reject(new Error(reason));
    this.#pending.clear();
  }

  protected send(method: keyof Api & string, parameters: unknown[]): Promise<unknown> {
    const id = this.#nextId;
    this.#nextId += 1;
    return new Promise((resolve, reject) => {
      if (this.#closedBecause !== undefined) {
        reject(new Error(this.#closedBecause));
        return;
      }
      this.#pending.set(id, { resolve, reject });
      this.#line.postMessage({ id, method, parameters } satisfies SignerRequest);
    });
  }

  #receive(response: SignerResponse): void {
    const pending = this.#pending.get(response.id);
    if (!pending) return;
    this.#pending.delete(response.id);
    if (response.kind === "done") pending.resolve(response.value as never);
    else pending.reject(response.isInvalid ? new InvalidRequest(response.message) : new Error(response.message));
  }
}

export class Signer extends Caller<SignerApi> implements SignerApi {
  constructor() {
    const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
    super(worker, () => worker.terminate());
    worker.onerror = (event) => this.close(event.message || "The signer could not start.");
  }

  hasWallet(): Promise<boolean> {
    return this.send("hasWallet", []) as Promise<boolean>;
  }

  unlock(passphrase: string): Promise<readonly DisposableAccount[]> {
    return this.send("unlock", [passphrase]) as Promise<readonly DisposableAccount[]>;
  }

  accounts(): Promise<readonly DisposableAccount[]> {
    return this.send("accounts", []) as Promise<readonly DisposableAccount[]>;
  }
}

export class Borrower extends Caller<BorrowerApi> {
  readonly #offered: MessagePort;

  constructor() {
    const { port1, port2 } = new MessageChannel();
    super(port1, () => port1.close());
    this.#offered = port2;
  }

  async borrow(wallet: WalletWorker, address: string): Promise<void> {
    await wallet.lend(address, this.#offered);
    if ((await this.send("address", [])) !== address) throw new Error("The wallet lent another account.");
  }
}
