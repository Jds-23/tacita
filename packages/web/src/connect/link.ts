import { ErrorCode, type Outcome, PROTOCOL, type PopupMessage, type Request } from "../../../connect/src/protocol";
import type { Asker, RequestSource, SourceState } from "./source";
import { Store } from "./store";

const MAXIMUM_ID_LENGTH = 128;
const MAXIMUM_XDR_LENGTH = 262_144;
const MAXIMUM_ADDRESS_LENGTH = 128;
const MAXIMUM_PASSPHRASE_LENGTH = 256;
const LOCAL_HOSTS: readonly string[] = ["localhost", "127.0.0.1"];
const ANY_ORIGIN = "*";

type Fields = Readonly<Record<string, unknown>>;

const isRecord = (value: unknown): value is Fields => typeof value === "object" && value !== null;

const isText = (value: unknown, maximum: number): value is string => typeof value === "string" && value.length > 0 && value.length <= maximum;

function isAllowedOrigin(origin: string): boolean {
  if (!URL.canParse(origin)) return false;
  const { protocol, hostname } = new URL(origin);
  return protocol === "https:" || (protocol === "http:" && LOCAL_HOSTS.includes(hostname));
}

function readRequest(value: unknown): Request | undefined {
  if (!isRecord(value)) return undefined;
  const { kind, xdr, address, networkPassphrase } = value;
  if (kind === "connect") return { kind };
  if (kind !== "transaction" && kind !== "authEntry") return undefined;
  if (!isText(xdr, MAXIMUM_XDR_LENGTH) || !isText(address, MAXIMUM_ADDRESS_LENGTH) || !isText(networkPassphrase, MAXIMUM_PASSPHRASE_LENGTH)) return undefined;
  return { kind, xdr, address, networkPassphrase };
}

export const isFramed = (): boolean => window.parent !== window;

const checkedAsker = (origin: string): Asker => ({ origin, name: undefined, trust: "checked" });

export function findOpener(): Window | undefined {
  return isFramed() ? undefined : ((window.opener as Window | null) ?? undefined);
}

export class Link extends Store<SourceState> implements RequestSource {
  readonly #opener: Window;
  #lastAnswer: { readonly id: string; readonly outcome: Outcome } | undefined;

  constructor(opener: Window) {
    super({ asker: undefined, open: undefined });
    this.#opener = opener;
    window.addEventListener("message", (event) => this.#receive(event));
    this.#opener.postMessage({ protocol: PROTOCOL, type: "ready" } satisfies PopupMessage, ANY_ORIGIN);
  }

  answer(id: string, outcome: Outcome): void {
    const { asker, open } = this.state();
    if (open?.id !== id) return;
    this.#lastAnswer = { id, outcome };
    this.#post(id, outcome);
    this.set({ asker, open: undefined });
  }

  #receive({ source, origin, data }: MessageEvent<unknown>): void {
    if (source !== this.#opener || !isAllowedOrigin(origin)) return;
    if (!isRecord(data) || data.protocol !== PROTOCOL || data.type !== "request" || !isText(data.id, MAXIMUM_ID_LENGTH)) return;
    const { asker = checkedAsker(origin), open } = this.state();
    if (asker.origin !== origin) return;
    const { id } = data;
    if (id === open?.id) return;
    if (!this.state().asker) this.set({ asker, open });
    if (id === this.#lastAnswer?.id) return this.#post(id, this.#lastAnswer.outcome);
    const request = readRequest(data.request);
    if (!request) return this.#refuse(id, ErrorCode.invalid, "The request is malformed.");
    if (open) return this.#refuse(id, ErrorCode.internal, "Another request is still open in the wallet window.");
    this.set({ asker, open: { id, request } });
  }

  #refuse(id: string, code: ErrorCode, message: string): void {
    this.#post(id, { kind: "failed", error: { code, message } });
  }

  #post(id: string, outcome: Outcome): void {
    const { asker } = this.state();
    if (!asker) throw new Error("no app is linked to this window");
    this.#opener.postMessage({ protocol: PROTOCOL, type: "answer", id, outcome } satisfies PopupMessage, asker.origin);
  }
}
