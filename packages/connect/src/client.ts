import { ErrorCode, PROTOCOL, TESTNET_PASSPHRASE, WALLET_URL } from "./protocol.js";
import type { Outcome, PopupMessage, Request, RequestMessage, SignRequest } from "./protocol.js";

const POPUP_NAME = "tacita-connect";
const POPUP_WIDTH = 440;
const POPUP_HEIGHT = 720;
const READY_LIMIT_MS = 60_000;
const CLOSED_POLL_MS = 250;
const CLOSED_POLLS_BEFORE_REJECTION = 2;
const REQUEST_ID_BYTES = 16;
const LOCAL_HOSTS = ["localhost", "127.0.0.1"];
const ERROR_CODES: readonly unknown[] = Object.values(ErrorCode);

const BLOCKED = "The browser blocked the Tacita window. Allow pop-ups for this site, and start the request from a click.";
const BUSY = "Another Tacita request is still open. Finish it in the Tacita window first.";
const CLOSED = "The Tacita window was closed before the request was answered.";
const CLOSED_EARLY =
  "The Tacita window was closed before it loaded, or a Cross-Origin-Opener-Policy header on this site or the wallet cut the link to it.";
const DISCONNECTED = "The app disconnected from Tacita before the request was answered.";
const NOT_READY = "The Tacita window did not load in time.";
const NO_ADDRESS = "No address was given and no Tacita account is connected.";
const NO_WINDOW = "Tacita can only be opened from a browser page.";
const WRONG_ADDRESS = "Tacita answered for a different address than the one requested.";
const WRONG_KIND = "Tacita sent an answer that does not match the request.";
const WRONG_NETWORK = "Tacita only signs for the Stellar test network.";
const WRONG_URL = "walletUrl must use https, or http on localhost or 127.0.0.1.";

export interface TacitaConnectOptions {
  readonly walletUrl?: string;
}

interface SignOptions {
  address?: string;
  networkPassphrase?: string;
}

interface PendingRequest {
  readonly popup: Window;
  readonly message: RequestMessage;
  readonly settle: (outcome: Outcome) => void;
}

export class TacitaConnectError extends Error {
  readonly code: ErrorCode;

  constructor(code: ErrorCode, message: string) {
    super(message);
    this.name = "TacitaConnectError";
    this.code = code;
  }
}

function parseWalletUrl(text: string): URL {
  const url = URL.canParse(text) ? new URL(text) : undefined;
  const isSafe = url?.protocol === "https:" || (url?.protocol === "http:" && LOCAL_HOSTS.includes(url.hostname));
  if (url === undefined || !isSafe) throw new TacitaConnectError(ErrorCode.invalid, WRONG_URL);
  return url;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isOutcome(value: unknown): value is Outcome {
  if (!isRecord(value)) return false;
  if (value.kind === "connected") return isFilled(value.address);
  if (value.kind === "signed") return isFilled(value.address) && isFilled(value.xdr);
  if (value.kind !== "failed" || !isRecord(value.error)) return false;
  return ERROR_CODES.includes(value.error.code) && typeof value.error.message === "string";
}

function isFilled(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function isPopupMessage(value: unknown): value is PopupMessage {
  if (!isRecord(value) || value.protocol !== PROTOCOL) return false;
  if (value.type === "ready") return true;
  return value.type === "answer" && typeof value.id === "string" && isOutcome(value.outcome);
}

function createRequestId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(REQUEST_ID_BYTES));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

function popupFeatures(): string {
  const left = Math.round(window.screenX + Math.max(0, window.outerWidth - POPUP_WIDTH) / 2);
  const top = Math.round(window.screenY + Math.max(0, window.outerHeight - POPUP_HEIGHT) / 2);
  return `popup,width=${POPUP_WIDTH},height=${POPUP_HEIGHT},left=${left},top=${top}`;
}

function failure(code: ErrorCode, message: string): Outcome {
  return { kind: "failed", error: { code, message } };
}

export class TacitaConnect {
  readonly #walletUrl: URL;
  #address: string | undefined;
  #popup: Window | undefined;
  #isPopupReady = false;
  #pending: PendingRequest | undefined;

  constructor(options?: TacitaConnectOptions) {
    this.#walletUrl = parseWalletUrl(options?.walletUrl ?? WALLET_URL);
  }

  get address(): string | undefined {
    return this.#address;
  }

  async connect(): Promise<{ address: string }> {
    const outcome = await this.#ask({ kind: "connect" });
    if (outcome.kind !== "connected") throw new TacitaConnectError(ErrorCode.internal, WRONG_KIND);
    this.#address = outcome.address;
    return { address: outcome.address };
  }

  async signTransaction(xdr: string, options?: SignOptions): Promise<{ signedTxXdr: string; signerAddress: string }> {
    const signed = await this.#sign("transaction", xdr, options);
    return { signedTxXdr: signed.xdr, signerAddress: signed.address };
  }

  async signAuthEntry(authEntry: string, options?: SignOptions): Promise<{ signedAuthEntry: string; signerAddress: string }> {
    const signed = await this.#sign("authEntry", authEntry, options);
    return { signedAuthEntry: signed.xdr, signerAddress: signed.address };
  }

  disconnect(): void {
    this.#address = undefined;
    this.#pending?.settle(failure(ErrorCode.declined, DISCONNECTED));
    this.#closePopup();
  }

  async #sign(kind: SignRequest["kind"], xdr: string, options?: SignOptions): Promise<{ xdr: string; address: string }> {
    const address = options?.address || this.#address;
    const networkPassphrase = options?.networkPassphrase || TESTNET_PASSPHRASE;
    if (!address) throw new TacitaConnectError(ErrorCode.invalid, NO_ADDRESS);
    if (networkPassphrase !== TESTNET_PASSPHRASE) throw new TacitaConnectError(ErrorCode.invalid, WRONG_NETWORK);
    const outcome = await this.#ask({ kind, xdr, address, networkPassphrase });
    if (outcome.kind !== "signed") throw new TacitaConnectError(ErrorCode.internal, WRONG_KIND);
    if (outcome.address !== address) throw new TacitaConnectError(ErrorCode.internal, WRONG_ADDRESS);
    return outcome;
  }

  async #ask(request: Request): Promise<Exclude<Outcome, { kind: "failed" }>> {
    if (typeof window === "undefined") throw new TacitaConnectError(ErrorCode.internal, NO_WINDOW);
    if (this.#pending !== undefined) {
      this.#pending.popup.focus();
      throw new TacitaConnectError(ErrorCode.invalid, BUSY);
    }
    const popup = this.#openPopup();
    const message: RequestMessage = { protocol: PROTOCOL, type: "request", id: createRequestId(), request };
    const outcome = await this.#exchange(popup, message);
    if (outcome.kind === "failed") throw new TacitaConnectError(outcome.error.code, outcome.error.message);
    return outcome;
  }

  #openPopup(): Window {
    if (this.#popup !== undefined && !this.#popup.closed && this.#isPopupReady) return this.#popup;
    const popup = window.open(this.#walletUrl.href, POPUP_NAME, popupFeatures());
    if (popup === null) throw new TacitaConnectError(ErrorCode.internal, BLOCKED);
    this.#popup = popup;
    this.#isPopupReady = false;
    return popup;
  }

  #closePopup(): void {
    this.#popup?.close();
    this.#popup = undefined;
    this.#isPopupReady = false;
  }

  #exchange(popup: Window, message: RequestMessage): Promise<Outcome> {
    return new Promise((resolve) => {
      const send = () => popup.postMessage(message, this.#walletUrl.origin);
      const settle = (outcome: Outcome) => {
        window.removeEventListener("message", receive);
        clearInterval(closedPoll);
        clearTimeout(readyLimit);
        this.#pending = undefined;
        resolve(outcome);
      };
      const receive = (event: MessageEvent<unknown>) => {
        if (event.source !== popup || event.origin !== this.#walletUrl.origin || !isPopupMessage(event.data)) return;
        if (event.data.type === "ready") {
          this.#isPopupReady = true;
          clearTimeout(readyLimit);
          send();
        } else if (event.data.id === message.id) {
          settle(event.data.outcome);
        }
      };
      let closedPolls = 0;
      const closedPoll = setInterval(() => {
        closedPolls = popup.closed ? closedPolls + 1 : 0;
        if (closedPolls < CLOSED_POLLS_BEFORE_REJECTION) return;
        settle(failure(ErrorCode.declined, this.#isPopupReady ? CLOSED : CLOSED_EARLY));
        this.#closePopup();
      }, CLOSED_POLL_MS);
      const readyLimit = setTimeout(() => {
        settle(failure(ErrorCode.internal, NOT_READY));
        this.#closePopup();
      }, READY_LIMIT_MS);
      window.addEventListener("message", receive);
      this.#pending = { popup, message, settle };
      if (!this.#isPopupReady) return;
      clearTimeout(readyLimit);
      send();
      popup.focus();
    });
  }
}
