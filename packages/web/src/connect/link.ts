import { ErrorCode, type Outcome, PROTOCOL, type PopupMessage, type Request } from "../../../connect/src/protocol";
import { Store } from "./store";

const MAXIMUM_ID_LENGTH = 128;
const MAXIMUM_XDR_LENGTH = 262_144;
const MAXIMUM_ADDRESS_LENGTH = 128;
const MAXIMUM_PASSPHRASE_LENGTH = 256;
const LOCAL_HOSTS: readonly string[] = ["localhost", "127.0.0.1"];
const ANY_ORIGIN = "*";

export interface OpenRequest {
  readonly id: string;
  readonly request: Request;
}

export interface LinkState {
  readonly origin: string | undefined;
  readonly open: OpenRequest | undefined;
}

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

export function findOpener(): Window | undefined {
  const isFramed = window.parent !== window;
  return isFramed ? undefined : ((window.opener as Window | null) ?? undefined);
}

export class Link extends Store<LinkState> {
  readonly #opener: Window;
  #lastAnswer: { readonly id: string; readonly outcome: Outcome } | undefined;

  constructor(opener: Window) {
    super({ origin: undefined, open: undefined });
    this.#opener = opener;
    window.addEventListener("message", (event) => this.#receive(event));
    this.#opener.postMessage({ protocol: PROTOCOL, type: "ready" } satisfies PopupMessage, ANY_ORIGIN);
  }

  answer(id: string, outcome: Outcome): void {
    const { origin, open } = this.state();
    if (open?.id !== id) return;
    this.#lastAnswer = { id, outcome };
    this.#post(id, outcome);
    this.set({ origin, open: undefined });
  }

  #receive({ source, origin, data }: MessageEvent<unknown>): void {
    if (source !== this.#opener || !isAllowedOrigin(origin)) return;
    if (!isRecord(data) || data.protocol !== PROTOCOL || data.type !== "request" || !isText(data.id, MAXIMUM_ID_LENGTH)) return;
    const { origin: pinned, open } = this.state();
    if (pinned !== undefined && pinned !== origin) return;
    const { id } = data;
    if (id === open?.id) return;
    if (pinned === undefined) this.set({ origin, open });
    if (id === this.#lastAnswer?.id) return this.#post(id, this.#lastAnswer.outcome);
    const request = readRequest(data.request);
    if (!request) return this.#refuse(id, ErrorCode.invalid, "The request is malformed.");
    if (open) return this.#refuse(id, ErrorCode.internal, "Another request is still open in the wallet window.");
    this.set({ origin, open: { id, request } });
  }

  #refuse(id: string, code: ErrorCode, message: string): void {
    this.#post(id, { kind: "failed", error: { code, message } });
  }

  #post(id: string, outcome: Outcome): void {
    const { origin } = this.state();
    if (origin === undefined) throw new Error("no app is linked to this window");
    this.#opener.postMessage({ protocol: PROTOCOL, type: "answer", id, outcome } satisfies PopupMessage, origin);
  }
}
