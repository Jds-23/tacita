import type { SignRequest } from "../../../connect/src/protocol";
import type { DisposableAccount } from "../wallet/protocol";
import type { Review, SignerApi } from "./api";
import { InvalidRequest, type SignerMethod, type SignerRequest, type SignerResponse } from "./channel";

export { InvalidRequest };

interface Pending {
  readonly resolve: (value: never) => void;
  readonly reject: (error: Error) => void;
}

export class Signer implements SignerApi {
  readonly #worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  readonly #pending = new Map<number, Pending>();
  #nextId = 0;
  #closedBecause: string | undefined;

  constructor() {
    this.#worker.onmessage = ({ data }: MessageEvent<SignerResponse>) => this.#receive(data);
    this.#worker.onerror = (event) => this.close(event.message || "The signer could not start.");
  }

  hasWallet(): Promise<boolean> {
    return this.#send("hasWallet");
  }

  unlock(passphrase: string): Promise<readonly DisposableAccount[]> {
    return this.#send("unlock", passphrase);
  }

  accounts(): Promise<readonly DisposableAccount[]> {
    return this.#send("accounts");
  }

  review(request: SignRequest): Promise<Review> {
    return this.#send("review", request);
  }

  sign(request: SignRequest): Promise<string> {
    return this.#send("sign", request);
  }

  close(reason: string): void {
    this.#closedBecause ??= reason;
    this.#worker.terminate();
    for (const { reject } of this.#pending.values()) reject(new Error(reason));
    this.#pending.clear();
  }

  #send<Name extends SignerMethod>(method: Name, ...parameters: Parameters<SignerApi[Name]>): ReturnType<SignerApi[Name]> {
    const id = this.#nextId;
    this.#nextId += 1;
    return new Promise((resolve, reject) => {
      if (this.#closedBecause !== undefined) {
        reject(new Error(this.#closedBecause));
        return;
      }
      this.#pending.set(id, { resolve, reject });
      this.#worker.postMessage({ id, method, parameters } satisfies SignerRequest);
    }) as ReturnType<SignerApi[Name]>;
  }

  #receive(response: SignerResponse): void {
    const pending = this.#pending.get(response.id);
    if (!pending) return;
    this.#pending.delete(response.id);
    if (response.kind === "done") pending.resolve(response.value as never);
    else pending.reject(response.isInvalid ? new InvalidRequest(response.message) : new Error(response.message));
  }
}
