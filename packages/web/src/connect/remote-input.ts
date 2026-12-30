import type { SignRequest } from "../../../connect/src/protocol";
import type { Asker, Trust } from "./source";

export const CHAIN = "stellar:testnet";

const NAMESPACE = "stellar";
const SIGN_TRANSACTION = "stellar_signXDR";
const METHODS: readonly string[] = [SIGN_TRANSACTION, "stellar_signAuthEntry"];
const MAXIMUM_LINK_LENGTH = 1_024;
const MAXIMUM_URL_LENGTH = 2_048;
const MAXIMUM_NAME_LENGTH = 64;
const MAXIMUM_XDR_LENGTH = 262_144;
const MAXIMUM_LIST_LENGTH = 256;
const LOOPBACK_HOSTS: ReadonlySet<string> = new Set(["127.0.0.1", "localhost"]);
const LINK_VERSION = "2";
const LINK_PATTERN = /^wc:([^@?]+)@(\d+)(?:\?(.*))?$/;
const KEY_PATTERN = /^[0-9a-f]{64}$/;
const SECONDS_PATTERN = /^\d{1,12}$/;
const INVISIBLE_PATTERN = /[\p{C}\s]+/gu;
const MAXIMUM_LIFETIME = 300_000;
const TRUST_ORDER: readonly Trust[] = ["checked", "verified", "unverified", "mismatch", "scam"];

const UNREADABLE_LINK = "This is not a WalletConnect link. Copy the link from the app again.";
const UNREADABLE_PROPOSAL = "The app sent a request that this wallet cannot read.";

type Fields = Readonly<Record<string, unknown>>;

interface Permissions {
  readonly chains: readonly string[];
  readonly methods: readonly string[];
  readonly events: readonly string[];
}

export interface Proposal {
  readonly asker: Asker;
  readonly methods: readonly string[];
  readonly expiry: unknown;
}

export interface Call {
  readonly chainId: string;
  readonly method: string;
  readonly input: unknown;
  readonly expiry: unknown;
}

export type Reading<Value> = { readonly value: Value } | { readonly problem: string };

const isRecord = (value: unknown): value is Fields => typeof value === "object" && value !== null && !Array.isArray(value);

const isText = (value: unknown, maximum: number): value is string => typeof value === "string" && value.length > 0 && value.length <= maximum;

function readList(value: unknown): readonly string[] | undefined {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.length > MAXIMUM_LIST_LENGTH) return undefined;
  return value.every((item) => typeof item === "string") ? value : undefined;
}

function readNamespaces(value: unknown): ReadonlyMap<string, Permissions> | undefined {
  const namespaces = new Map<string, Permissions>();
  if (value === undefined) return namespaces;
  if (!isRecord(value)) return undefined;
  for (const [name, permissions] of Object.entries(value)) {
    if (!isRecord(permissions)) return undefined;
    const chains = readList(permissions.chains);
    const methods = readList(permissions.methods);
    const events = readList(permissions.events);
    if (!chains || !methods || !events) return undefined;
    namespaces.set(name, { chains, methods, events });
  }
  return namespaces;
}

function excessOf(required: ReadonlyMap<string, Permissions>): string | undefined {
  for (const [name, { chains, methods, events }] of required) {
    if (name !== NAMESPACE || chains.some((chain) => chain !== CHAIN)) return "The app requires another network. This wallet only works on Stellar testnet.";
    if (methods.some((method) => !METHODS.includes(method)) || events.length > 0) return "The app requires permissions that this wallet does not give.";
  }
  return undefined;
}

function readOrigin(url: unknown): string | undefined {
  if (!isText(url, MAXIMUM_URL_LENGTH) || !URL.canParse(url)) return undefined;
  const { protocol, hostname, origin } = new URL(url);
  return protocol === "https:" || (protocol === "http:" && LOOPBACK_HOSTS.has(hostname)) ? origin : undefined;
}

function readName(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const visible = value.slice(0, MAXIMUM_URL_LENGTH).replace(INVISIBLE_PATTERN, " ").trim();
  return [...visible].slice(0, MAXIMUM_NAME_LENGTH).join("") || undefined;
}

function readVerification(context: unknown): { readonly trust: Trust; readonly origin: string | undefined } {
  const verified = isRecord(context) && isRecord(context.verified) ? context.verified : {};
  const origin = readOrigin(verified.origin);
  if (verified.isScam === true) return { trust: "scam", origin };
  if (verified.validation === "INVALID") return { trust: "mismatch", origin };
  if (verified.validation === "VALID" && origin !== undefined) return { trust: "verified", origin };
  return { trust: "unverified", origin: undefined };
}

export const worstTrust = (known: Trust, context: unknown): Trust => {
  const { trust } = readVerification(context);
  return TRUST_ORDER.indexOf(trust) > TRUST_ORDER.indexOf(known) ? trust : known;
};

export function readLink(text: string, now: number): Reading<string> {
  const link = text.trim();
  if (link.length > MAXIMUM_LINK_LENGTH) return { problem: UNREADABLE_LINK };
  const [, topic = "", version, query = ""] = LINK_PATTERN.exec(link) ?? [];
  if (version === undefined) return { problem: UNREADABLE_LINK };
  if (version !== LINK_VERSION) return { problem: "The app uses an old version of WalletConnect that no longer works." };
  const parameters = new URLSearchParams(query);
  const expiry = parameters.get("expiryTimestamp");
  if (!KEY_PATTERN.test(topic) || !KEY_PATTERN.test(parameters.get("symKey") ?? "") || !parameters.get("relay-protocol")) return { problem: UNREADABLE_LINK };
  if (expiry !== null && !SECONDS_PATTERN.test(expiry)) return { problem: UNREADABLE_LINK };
  if (expiry !== null && Number(expiry) * 1_000 <= now) return { problem: "This link has expired. Get a new one from the app." };
  return { value: link };
}

export function readProposal(parameters: unknown, context: unknown): Reading<Proposal> {
  if (!isRecord(parameters) || !isRecord(parameters.proposer) || !isRecord(parameters.proposer.metadata)) return { problem: UNREADABLE_PROPOSAL };
  const required = readNamespaces(parameters.requiredNamespaces);
  const optional = readNamespaces(parameters.optionalNamespaces);
  if (!required || !optional) return { problem: UNREADABLE_PROPOSAL };
  const excess = excessOf(required);
  if (excess !== undefined) return { problem: excess };
  const offered = [required.get(NAMESPACE), optional.get(NAMESPACE)].flatMap((permissions) => (permissions?.chains.includes(CHAIN) ? permissions.methods : []));
  if (!offered.includes(SIGN_TRANSACTION)) return { problem: "The app did not ask to sign on Stellar testnet. Check that it is set to testnet." };
  const { name, url } = parameters.proposer.metadata;
  const claimed = readOrigin(url);
  if (claimed === undefined) return { problem: "The app did not give a valid https address, so this wallet cannot show who is asking." };
  const { trust, origin } = readVerification(context);
  return {
    value: {
      asker: { origin: trust === "verified" && origin !== undefined ? origin : claimed, name: readName(name), trust },
      methods: METHODS.filter((method) => offered.includes(method)),
      expiry: parameters.expiryTimestamp,
    },
  };
}

export function readCall(parameters: unknown): Call | undefined {
  if (!isRecord(parameters) || !isRecord(parameters.request)) return undefined;
  const { chainId } = parameters;
  const { method, params, expiryTimestamp } = parameters.request;
  if (typeof chainId !== "string" || typeof method !== "string") return undefined;
  return { chainId, method, input: params, expiry: expiryTimestamp };
}

export function readSignRequest(method: string, parameters: unknown, address: string, networkPassphrase: string): SignRequest | undefined {
  if (!isRecord(parameters)) return undefined;
  const isTransaction = method === SIGN_TRANSACTION;
  const xdr = isTransaction ? parameters.xdr : parameters.entryXdr;
  if (!isText(xdr, MAXIMUM_XDR_LENGTH)) return undefined;
  return { kind: isTransaction ? "transaction" : "authEntry", xdr, address, networkPassphrase };
}

export function readExpiry(seconds: unknown, now: number): number {
  if (typeof seconds !== "number" || !Number.isFinite(seconds)) return now + MAXIMUM_LIFETIME;
  return Math.min(seconds * 1_000, now + MAXIMUM_LIFETIME);
}
