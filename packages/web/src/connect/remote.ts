import { ErrorCode, type Failure, type Outcome, type Request, type SignRequest } from "../../../connect/src/protocol";
import { hasWalletConnect, network } from "../config";
import { Relay, type RpcError } from "./relay";
import { CHAIN, readExpiry, readLink, readProposal, readSignRequest, worstTrust } from "./remote-input";
import type { RemoteSource, RemoteState } from "./source";
import { Store } from "./store";

const PAIR_LIMIT = 30_000;
const REJECTED: RpcError = { code: 5000, message: "User rejected." };
const ALREADY_LINKED: RpcError = { code: 5000, message: "The wallet window is already linked to an app." };
const BUSY: RpcError = { code: -32002, message: "Another request is still open in the wallet." };
const UNSUPPORTED: RpcError = { code: 5101, message: "The wallet did not approve this method on this network." };
const MALFORMED: RpcError = { code: -32602, message: "The request is malformed." };
const UNSUPPORTED_PROPOSAL_CODE = 5100;
const INVALID_CODE = -32602;
const INTERNAL_CODE = -32603;

const TURNED_OFF = "WalletConnect is turned off in this copy of the wallet.";
const NOT_LOADED = "WalletConnect could not be loaded. Check your internet connection and try again.";
const NO_RELAY = "The WalletConnect relay did not answer. Check your internet connection and try again.";
const NO_PROPOSAL = "The app did not answer. Get a new link from the app and try again.";
const PROPOSAL_EXPIRED = "The app stopped waiting. Get a new link from the app and try again.";
const NOT_APPROVED = "The app could not be told that you approved. Get a new link from the app and try again.";
const UNDELIVERED = "An answer could not be delivered, so the connection to the app was closed.";
const SESSION_OVER = "The connection was closed by the app or expired.";

interface Line {
  readonly settle: () => void;
  relay: Relay | undefined;
  proposal: { readonly id: number; readonly methods: readonly string[] } | undefined;
  address: string | undefined;
  approving: Promise<void> | undefined;
  topic: string | undefined;
  expiry: number;
  timer: number | undefined;
}

interface SessionRequest {
  readonly id: number;
  readonly topic: string;
  readonly params: { readonly chainId: string; readonly request: { readonly method: string; readonly params: unknown; readonly expiryTimestamp?: number } };
  readonly verifyContext: unknown;
}

const idle = (problem?: string): RemoteState => ({ asker: undefined, open: undefined, phase: { kind: "idle", problem } });

function toRpcError({ code, message }: Failure): RpcError {
  if (code === ErrorCode.declined) return REJECTED;
  return { code: code === ErrorCode.invalid ? INVALID_CODE : INTERNAL_CODE, message };
}

class Remote extends Store<RemoteState> implements RemoteSource {
  #line: Line | undefined;

  constructor() {
    super(idle());
  }

  async pair(uri: string): Promise<void> {
    if (this.#line) return;
    if (!hasWalletConnect) return this.set(idle(TURNED_OFF));
    const link = readLink(uri, Date.now());
    if ("problem" in link) return this.set(idle(link.problem));
    await new Promise<void>((settle) => {
      const line: Line = { settle, relay: undefined, proposal: undefined, address: undefined, approving: undefined, topic: undefined, expiry: 0, timer: undefined };
      this.#line = line;
      this.set({ ...idle(), phase: { kind: "pairing" } });
      line.timer = window.setTimeout(() => this.#leave(line, idle(line.relay?.isConnected ? NO_PROPOSAL : NO_RELAY)), PAIR_LIMIT);
      void this.#start(line, link.value);
    });
  }

  answer(id: string, outcome: Outcome): void {
    const line = this.#line;
    const { open } = this.state();
    if (!line || open?.id !== id) return;
    if (line.expiry <= Date.now()) return this.#expire(line, id);
    if (open.request.kind === "connect") this.#answerProposal(line, outcome);
    else this.#answerRequest(line, Number(id), open.request.kind, outcome);
  }

  close(): void {
    if (this.#line) this.#leave(this.#line, idle());
    else this.set(idle());
  }

  async #start(line: Line, link: string): Promise<void> {
    try {
      const relay = await Relay.open(() => this.#end(line, UNDELIVERED));
      if (this.#line !== line) return void relay.close(undefined, undefined);
      line.relay = relay;
      const { client } = relay;
      client.on("session_proposal", ({ id, params, verifyContext }) => this.#propose(line, relay, id, params, verifyContext));
      client.on("session_request", (request) => this.#request(line, relay, request));
      client.on("session_request_expire", ({ id }) => this.#expire(line, String(id)));
      client.on("session_delete", () => this.#end(line, SESSION_OVER));
      client.on("session_expire", () => this.#end(line, SESSION_OVER));
      await client.pair({ uri: link });
    } catch {
      this.#leave(line, idle(line.relay ? NO_RELAY : NOT_LOADED));
    }
  }

  #propose(line: Line, relay: Relay, id: number, parameters: { readonly expiryTimestamp: number }, context: unknown): void {
    if (this.#line !== line) return;
    if (line.proposal) return void relay.client.reject({ id, reason: ALREADY_LINKED }).catch(() => this.#end(line, UNDELIVERED));
    const proposal = readProposal(parameters, context);
    if ("problem" in proposal) {
      line.proposal = { id, methods: [] };
      return this.#leave(line, idle(proposal.problem), { code: UNSUPPORTED_PROPOSAL_CODE, message: proposal.problem });
    }
    const { asker, methods } = proposal.value;
    line.proposal = { id, methods };
    this.set({ ...this.state(), asker });
    this.#open(line, id, { kind: "connect" }, readExpiry(parameters.expiryTimestamp, Date.now()));
    line.settle();
  }

  #request(line: Line, relay: Relay, { id, topic, params, verifyContext }: SessionRequest): void {
    if (this.#line !== line || !relay.ownsSession(topic)) return;
    const refuse = (error: RpcError): void => void relay.refuse(topic, id, error).catch(() => this.#end(line, UNDELIVERED));
    const { address, proposal } = line;
    const { chainId, request } = params;
    if (address === undefined || chainId !== CHAIN || !proposal?.methods.includes(request.method)) return refuse(UNSUPPORTED);
    const { asker, open } = this.state();
    if (open?.id === String(id)) return;
    if (asker) this.set({ ...this.state(), asker: { ...asker, trust: worstTrust(asker.trust, verifyContext) } });
    if (open) return refuse(BUSY);
    const signRequest = readSignRequest(request.method, request.params, address, network.passphrase);
    if (!signRequest) return refuse(MALFORMED);
    const now = Date.now();
    const expiry = readExpiry(request.expiryTimestamp, now);
    if (expiry <= now) return;
    line.topic = topic;
    this.#open(line, id, signRequest, expiry);
  }

  #open(line: Line, id: number, request: Request, expiry: number): void {
    window.clearTimeout(line.timer);
    line.expiry = expiry;
    line.timer = window.setTimeout(() => this.#expire(line, String(id)), expiry - Date.now());
    this.set({ ...this.state(), open: { id: String(id), request } });
  }

  #drop(line: Line): void {
    window.clearTimeout(line.timer);
    this.set({ ...this.state(), open: undefined });
  }

  #expire(line: Line, id: string): void {
    const { open } = this.state();
    if (this.#line !== line || open?.id !== id) return;
    if (open.request.kind === "connect") this.#leave(line, idle(PROPOSAL_EXPIRED));
    else this.#drop(line);
  }

  #answerProposal(line: Line, outcome: Outcome): void {
    const { relay, proposal } = line;
    if (!relay || !proposal || outcome.kind === "signed") throw new Error("a connection cannot be answered with a signature");
    if (outcome.kind === "failed") return this.#leave(line, idle(), toRpcError(outcome.error));
    line.address = outcome.address;
    line.approving = relay.approve(proposal.id, {
      stellar: { chains: [CHAIN], accounts: [`${CHAIN}:${outcome.address}`], methods: [...proposal.methods], events: [] },
    });
    line.approving.then(
      () => this.#line === line && this.set({ ...this.state(), phase: { kind: "linked" } }),
      () => this.#leave(line, idle(NOT_APPROVED)),
    );
    this.#drop(line);
  }

  #answerRequest(line: Line, id: number, kind: SignRequest["kind"], outcome: Outcome): void {
    const { relay, topic } = line;
    if (!relay || topic === undefined || outcome.kind === "connected") throw new Error("a signature request cannot be answered with a connection");
    this.#drop(line);
    if (outcome.kind === "failed") return void relay.refuse(topic, id, toRpcError(outcome.error)).catch(() => this.#end(line, UNDELIVERED));
    const { xdr, address } = outcome;
    const result = kind === "transaction" ? { signedXDR: xdr } : { signedAuthEntry: xdr, signerAddress: address };
    void relay.client.respond({ topic, response: { id, jsonrpc: "2.0", result } }).catch(() => this.#end(line, UNDELIVERED));
  }

  #end(line: Line, reason: string): void {
    this.#leave(line, { ...this.state(), open: undefined, phase: { kind: "ended", reason } });
  }

  #leave(line: Line, state: RemoteState, refusal: RpcError = REJECTED): void {
    if (this.#line !== line) return;
    this.#line = undefined;
    window.clearTimeout(line.timer);
    const { relay, proposal, address, approving } = line;
    void relay?.close(approving, proposal && address === undefined ? { id: proposal.id, error: refusal } : undefined);
    this.set(state);
    line.settle();
  }
}

export const createRemote = (): RemoteSource => new Remote();
