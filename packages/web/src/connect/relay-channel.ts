const MAXIMUM_TOPIC_LENGTH = 128;

export interface RpcError {
  readonly code: number;
  readonly message: string;
}

export interface Refusal {
  readonly id: number;
  readonly error: RpcError;
}

export interface Identity {
  readonly url: string;
  readonly icon: string;
}

export interface Carried {
  readonly token: string;
  readonly messageId: string;
}

export type Namespaces = Record<string, { chains: string[]; accounts: string[]; methods: string[]; events: string[] }>;

export type RelayCommand =
  | { readonly kind: "start"; readonly link: string; readonly identity: Identity }
  | { readonly kind: "approve"; readonly id: number; readonly namespaces: Namespaces }
  | { readonly kind: "reject"; readonly id: number; readonly error: RpcError }
  | { readonly kind: "respond"; readonly topic: string; readonly id: number; readonly result: Readonly<Record<string, string>> }
  | { readonly kind: "refuse"; readonly topic: string; readonly id: number; readonly error: RpcError }
  | { readonly kind: "close"; readonly refusal: Refusal | undefined };

type PlainKind = "reached" | "unreachable" | "approved" | "unapproved" | "undelivered" | "over" | "closed";

export type RelayEvent =
  | { readonly kind: PlainKind }
  | { readonly kind: "expired"; readonly id: number }
  | { readonly kind: "proposal"; readonly id: number; readonly parameters: unknown; readonly attestation: unknown }
  | { readonly kind: "request"; readonly id: number; readonly topic: string; readonly parameters: unknown; readonly attestation: unknown };

export type LiveEvent = Exclude<RelayEvent, { readonly kind: "closed" }> | { readonly kind: Exclude<PlainKind, "closed"> };

const PLAIN_KINDS: ReadonlySet<unknown> = new Set<PlainKind>(["reached", "unreachable", "approved", "unapproved", "undelivered", "over", "closed"]);

const isPlain = (kind: unknown): kind is PlainKind => PLAIN_KINDS.has(kind);

export function readRelayEvent(value: unknown): RelayEvent | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const { kind, id, topic, parameters, attestation } = value as Readonly<Record<string, unknown>>;
  if (isPlain(kind)) return { kind };
  if (typeof id !== "number" || !Number.isSafeInteger(id)) return undefined;
  if (kind === "expired") return { kind, id };
  if (kind === "proposal") return { kind, id, parameters, attestation };
  if (kind !== "request" || typeof topic !== "string" || topic.length > MAXIMUM_TOPIC_LENGTH) return undefined;
  return { kind, id, topic, parameters, attestation };
}
