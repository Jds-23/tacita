import { ErrorCode, type Failure, type Outcome, type Request, type SignRequest } from "../../../connect/src/protocol";
import { hasWalletConnect, network } from "../config";
import type { LiveEvent, RpcError } from "./relay-channel";
import { RelayClient } from "./relay-client";
import { CHAIN, readCall, readExpiry, readLink, readProposal, readSignRequest, worstTrust } from "./remote-input";
import type { RemoteSource, RemoteState } from "./source";
import { Store } from "./store";
import { verifyOrigin } from "./verification";

const PAIR_LIMIT = 30_000;
const FAILED_CODE = -32000;
const REJECTED: RpcError = { code: 5000, message: "User rejected." };
const ALREADY_LINKED: RpcError = { code: 5000, message: "The wallet window is already linked to an app." };
const BUSY: RpcError = { code: -32002, message: "Another request is still open in the wallet." };
const UNSUPPORTED: RpcError = { code: 5101, message: "The wallet did not approve this method on this network." };
const MALFORMED: RpcError = { code: FAILED_CODE, message: "The request is malformed." };
const UNSUPPORTED_PROPOSAL_CODE = 5100;

const TURNED_OFF = "WalletConnect is turned off in this copy of the wallet.";
const NOT_LOADED = "WalletConnect could not be loaded. Check your internet connection and try again.";
const NO_RELAY = "The WalletConnect relay did not answer. Check your internet connection and try again.";
const NO_PROPOSAL = "The app did not answer. Get a new link from the app and try again.";
const PROPOSAL_EXPIRED = "The app stopped waiting. Get a new link from the app and try again.";
const NOT_APPROVED = "The app could not be told that you approved. Get a new link from the app and try again.";
const UNDELIVERED = "An answer could not be delivered, so the connection to the app was closed.";
const BROKEN = "The connection to WalletConnect broke, so it was closed.";
const SESSION_OVER = "The connection was closed by the app or expired.";

interface Line {
  readonly settle: () => void;
  relay: RelayClient | undefined;
  isReached: boolean;
  proposal: { readonly id: number; readonly methods: readonly string[] } | undefined;
  address: string | undefined;
  topic: string | undefined;
  checking: number | undefined;
  expiry: number;
  timer: number | undefined;
}

type ProposalEvent = Extract<LiveEvent, { readonly kind: "proposal" }>;
type RequestEvent = Extract<LiveEvent, { readonly kind: "request" }>;

const idle = (problem?: string, isLate = false): RemoteState => ({ asker: undefined, open: undefined, phase: { kind: "idle", problem, isLate } });

function toRpcError({ code, message }: Failure): RpcError {
  return code === ErrorCode.declined ? REJECTED : { code: FAILED_CODE, message };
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
      const line: Line = { settle, relay: undefined, isReached: false, proposal: undefined, address: undefined, topic: undefined, checking: undefined, expiry: 0, timer: undefined };
      this.#line = line;
      this.set({ ...idle(), phase: { kind: "pairing" } });
      line.timer = window.setTimeout(() => this.#leave(line, idle(line.isReached ? NO_PROPOSAL : NO_RELAY)), PAIR_LIMIT);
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
      const relay = await RelayClient.open((event) => this.#receive(line, event));
      if (this.#line !== line) return relay.close(undefined);
      line.relay = relay;
      const { origin, href } = window.location;
      relay.send({ kind: "start", link, identity: { url: origin, icon: new URL("./icon.svg", href).href } });
    } catch {
      this.#leave(line, idle(NOT_LOADED));
    }
  }

  #receive(line: Line, event: LiveEvent): void {
    if (this.#line !== line) return;
    switch (event.kind) {
      case "reached":
        line.isReached = true;
        return;
      case "proposal":
        return void this.#propose(line, event);
      case "request":
        return void this.#request(line, event);
      case "expired":
        if (line.checking === event.id) line.checking = undefined;
        return this.#expire(line, String(event.id));
      case "approved":
        if (line.address !== undefined) this.set({ ...this.state(), phase: { kind: "linked" } });
        return;
      case "unapproved":
        return this.#leave(line, idle(NOT_APPROVED));
      case "undelivered":
        return this.#end(line, UNDELIVERED);
      case "over":
        return this.#end(line, SESSION_OVER);
      case "unreachable":
        return line.address === undefined ? this.#leave(line, idle(NO_RELAY)) : this.#end(line, BROKEN);
    }
  }

  async #propose(line: Line, { id, parameters, attestation }: ProposalEvent): Promise<void> {
    if (line.proposal) return line.relay?.send({ kind: "reject", id, error: ALREADY_LINKED });
    const proposal = readProposal(parameters);
    if ("problem" in proposal) {
      line.proposal = { id, methods: [] };
      return this.#leave(line, idle(proposal.problem), { code: UNSUPPORTED_PROPOSAL_CODE, message: proposal.problem });
    }
    const { origin, name, methods, expiry } = proposal.value;
    line.proposal = { id, methods };
    const trust = await verifyOrigin(attestation, origin);
    if (this.#line !== line) return;
    this.set({ ...this.state(), asker: { origin, name, trust } });
    this.#open(line, id, { kind: "connect" }, readExpiry(expiry, Date.now()));
    line.settle();
  }

  async #request(line: Line, { id, topic, parameters, attestation }: RequestEvent): Promise<void> {
    const refuse = (error: RpcError): void => line.relay?.send({ kind: "refuse", topic, id, error });
    const { address, proposal } = line;
    const call = readCall(parameters);
    if (!call) return refuse(MALFORMED);
    if (line.topic !== undefined && line.topic !== topic) return refuse(UNSUPPORTED);
    const { chainId, method, input, expiry: deadline } = call;
    if (address === undefined || chainId !== CHAIN || !proposal?.methods.includes(method)) return refuse(UNSUPPORTED);
    const { open } = this.state();
    if (open?.id === String(id) || line.checking === id) return;
    const judging = this.#judge(line, attestation);
    if (open || line.checking !== undefined) return refuse(BUSY);
    const signRequest = readSignRequest(method, input, address, network.passphrase);
    if (!signRequest) return refuse(MALFORMED);
    const now = Date.now();
    const expiry = readExpiry(deadline, now);
    if (expiry <= now) return;
    line.topic = topic;
    line.checking = id;
    await judging;
    if (this.#line !== line || line.checking !== id) return;
    line.checking = undefined;
    if (expiry > Date.now()) this.#open(line, id, signRequest, expiry);
  }

  async #judge(line: Line, attestation: unknown): Promise<void> {
    const claimed = this.state().asker?.origin;
    if (claimed === undefined) return;
    const trust = await verifyOrigin(attestation, claimed);
    const { asker } = this.state();
    if (this.#line === line && asker) this.set({ ...this.state(), asker: { ...asker, trust: worstTrust(asker.trust, trust) } });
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
    if (open.request.kind === "connect") this.#leave(line, idle(PROPOSAL_EXPIRED, true));
    else this.#drop(line);
  }

  #answerProposal(line: Line, outcome: Outcome): void {
    const { relay, proposal } = line;
    if (!relay || !proposal || outcome.kind === "signed") throw new Error("a connection cannot be answered with a signature");
    if (outcome.kind === "failed") return this.#leave(line, idle(), toRpcError(outcome.error));
    line.address = outcome.address;
    relay.send({
      kind: "approve",
      id: proposal.id,
      namespaces: { stellar: { chains: [CHAIN], accounts: [`${CHAIN}:${outcome.address}`], methods: [...proposal.methods], events: [] } },
    });
    this.#drop(line);
  }

  #answerRequest(line: Line, id: number, kind: SignRequest["kind"], outcome: Outcome): void {
    const { relay, topic } = line;
    if (!relay || topic === undefined || outcome.kind === "connected") throw new Error("a signature request cannot be answered with a connection");
    this.#drop(line);
    if (outcome.kind === "failed") return relay.send({ kind: "refuse", topic, id, error: toRpcError(outcome.error) });
    const { xdr, address } = outcome;
    const result = kind === "transaction" ? { signedXDR: xdr } : { signedAuthEntry: xdr, signerAddress: address };
    relay.send({ kind: "respond", topic, id, result });
  }

  #end(line: Line, reason: string): void {
    this.#leave(line, { ...this.state(), open: undefined, phase: { kind: "ended", reason } });
  }

  #leave(line: Line, state: RemoteState, refusal: RpcError = REJECTED): void {
    if (this.#line !== line) return;
    this.#line = undefined;
    window.clearTimeout(line.timer);
    const { relay, proposal, address } = line;
    relay?.close(proposal && address === undefined ? { id: proposal.id, error: refusal } : undefined);
    this.set(state);
    line.settle();
  }
}

export const createRemote = (): RemoteSource => new Remote();
