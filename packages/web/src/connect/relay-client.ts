import workerUrl from "./relay-worker.ts?worker&url";
import { type LiveEvent, type RelayCommand, type Refusal, readRelayEvent } from "./relay-channel";

const CLOSE_LIMIT = 10_000;
const SCRIPT_TYPE = "text/javascript";

function asDataUrl(script: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("the relay worker could not be read"));
    reader.readAsDataURL(script);
  });
}

async function isolatedScript(): Promise<string> {
  if (import.meta.env.DEV) return workerUrl;
  const response = await fetch(workerUrl);
  if (!response.ok) throw new Error("the relay worker could not be loaded");
  return asDataUrl(new Blob([await response.arrayBuffer()], { type: SCRIPT_TYPE }));
}

export class RelayClient {
  readonly #worker: Worker;
  #listener: ((event: LiveEvent) => void) | undefined;

  static async open(listener: (event: LiveEvent) => void): Promise<RelayClient> {
    return new RelayClient(new Worker(await isolatedScript(), { type: "module" }), listener);
  }

  private constructor(worker: Worker, listener: (event: LiveEvent) => void) {
    this.#worker = worker;
    this.#listener = listener;
    worker.onmessage = ({ data }: MessageEvent<unknown>) => this.#receive(data);
    worker.onerror = () => this.#listener?.({ kind: "unreachable" });
  }

  send(command: RelayCommand): void {
    this.#worker.postMessage(command);
  }

  close(refusal: Refusal | undefined): void {
    this.#listener = undefined;
    this.send({ kind: "close", refusal });
    setTimeout(() => this.#worker.terminate(), CLOSE_LIMIT);
  }

  #receive(data: unknown): void {
    const event = readRelayEvent(data);
    if (event?.kind === "closed") this.#worker.terminate();
    this.#listener?.(!event || event.kind === "closed" ? { kind: "unreachable" } : event);
  }
}
