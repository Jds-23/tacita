export class InvalidRequest extends Error {}

export interface SignerRequest {
  readonly id: number;
  readonly method: string;
  readonly parameters: unknown[];
}

export type SignerResponse =
  | { readonly id: number; readonly kind: "done"; readonly value: unknown }
  | { readonly id: number; readonly kind: "failed"; readonly message: string; readonly isInvalid: boolean };

export interface Loan {
  readonly key: Uint8Array<ArrayBuffer>;
  readonly port: MessagePort;
}

export interface ServingLine {
  onmessage: ((event: MessageEvent<SignerRequest>) => void) | null;
  postMessage(message: SignerResponse): void;
}

type Handler = (...values: never[]) => Promise<unknown>;

export function serve(handlers: object, line: ServingLine, ready: Promise<unknown> = Promise.resolve()): void {
  const known = new Map(Object.entries(handlers) as [string, Handler][]);
  const answer = async ({ id, method, parameters }: SignerRequest): Promise<SignerResponse> => {
    try {
      await ready;
      const handler = known.get(method);
      if (!handler) throw new Error("the signer does not know this method");
      return { id, kind: "done", value: await handler(...(parameters as never[])) };
    } catch (error) {
      return { id, kind: "failed", message: error instanceof Error ? error.message : String(error), isInvalid: error instanceof InvalidRequest };
    }
  };
  let queue = Promise.resolve();
  line.onmessage = ({ data }) => {
    queue = queue.then(async () => line.postMessage(await answer(data)));
  };
}
