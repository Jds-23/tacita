import type { ProverRequest, ProverResponse, SpendProof, SpendWitness } from "./types.js";

export type { DummyInput, NoteInput, SpendInput, SpendOutput, SpendProof, SpendWitness } from "./types.js";

export class ProverError extends Error {
  override readonly name = "ProverError";
}

interface Pending {
  readonly resolve: (response: ProverResponse) => void;
  readonly reject: (error: ProverError) => void;
}

type RequestBody = ProverRequest extends infer Request
  ? Request extends ProverRequest
    ? Omit<Request, "id">
    : never
  : never;

export class Prover {
  readonly #pending = new Map<number, Pending>();
  #worker: Worker | undefined;
  #nextId = 0;

  async prove(witness: SpendWitness): Promise<SpendProof> {
    const response = await this.#send({ kind: "prove", witness });
    if (response.kind !== "proved") throw new ProverError(`unexpected ${response.kind} response`);
    return response.result;
  }

  async verify(publicValues: Uint8Array, proof: Uint8Array): Promise<void> {
    const response = await this.#send({ kind: "verify", publicValues, proof });
    if (response.kind !== "verified") throw new ProverError(`unexpected ${response.kind} response`);
  }

  close(): void {
    this.#stop("the prover was closed");
  }

  #send(body: RequestBody): Promise<ProverResponse> {
    const id = this.#nextId;
    this.#nextId += 1;
    const worker = this.#start();
    return new Promise((resolve, reject) => {
      this.#pending.set(id, { resolve, reject });
      worker.postMessage({ ...body, id });
    });
  }

  #start(): Worker {
    if (this.#worker) return this.#worker;
    const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    worker.onmessage = ({ data }: MessageEvent<ProverResponse>) => this.#receive(data);
    worker.onerror = (event) => this.#stop(event.message || "the prover worker failed to load");
    this.#worker = worker;
    return worker;
  }

  #receive(response: ProverResponse): void {
    const pending = this.#pending.get(response.id);
    this.#pending.delete(response.id);
    if (response.kind === "failed") {
      pending?.reject(new ProverError(response.message));
      if (response.isFatal) this.#stop(response.message);
    } else {
      pending?.resolve(response);
    }
  }

  #stop(message: string): void {
    this.#worker?.terminate();
    this.#worker = undefined;
    for (const pending of this.#pending.values()) pending.reject(new ProverError(message));
    this.#pending.clear();
  }
}
