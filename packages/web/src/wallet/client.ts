import type { Method, ProvingStage, WalletApi, WorkerRequest, WorkerResponse } from "./protocol";

type StageListener = (stage: ProvingStage) => void;

interface Pending {
  readonly resolve: (value: never) => void;
  readonly reject: (error: Error) => void;
  readonly onStage: StageListener | undefined;
}

export class WalletWorker {
  readonly #worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  readonly #pending = new Map<number, Pending>();
  #nextId = 0;

  constructor() {
    this.#worker.onmessage = ({ data }: MessageEvent<WorkerResponse>) => this.#receive(data);
    this.#worker.onerror = (event) => this.close(event.message || "The wallet worker could not start.");
  }

  call<Name extends Method>(name: Name, ...parameters: Parameters<WalletApi[Name]>): ReturnType<WalletApi[Name]> {
    return this.#send(name, parameters) as ReturnType<WalletApi[Name]>;
  }

  prove(onStage: StageListener, ...parameters: Parameters<WalletApi["prove"]>): ReturnType<WalletApi["prove"]> {
    return this.#send("prove", parameters, onStage) as ReturnType<WalletApi["prove"]>;
  }

  lend(address: string, port: MessagePort): Promise<void> {
    return this.#send("startLoan", [address, port], undefined, [port]) as Promise<void>;
  }

  close(reason: string): void {
    this.#worker.terminate();
    for (const { reject } of this.#pending.values()) reject(new Error(reason));
    this.#pending.clear();
  }

  #send(method: Method, parameters: unknown[], onStage?: StageListener, transfer: Transferable[] = []): Promise<unknown> {
    const id = this.#nextId;
    this.#nextId += 1;
    return new Promise((resolve, reject) => {
      this.#pending.set(id, { resolve, reject, onStage });
      this.#worker.postMessage({ id, method, parameters } satisfies WorkerRequest, transfer);
    });
  }

  #receive(response: WorkerResponse): void {
    const pending = this.#pending.get(response.id);
    if (!pending) return;
    if (response.kind === "stage") {
      pending.onStage?.(response.stage);
      return;
    }
    this.#pending.delete(response.id);
    if (response.kind === "done") pending.resolve(response.value as never);
    else pending.reject(new Error(response.message));
  }
}
