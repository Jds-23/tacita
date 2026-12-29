export type ServiceName = "relayer" | "indexer" | "faucet" | "Stellar RPC";

export type Refusal =
  | "malformed_request"
  | "unsupported_asset"
  | "fee_too_low"
  | "expired"
  | "unknown_root"
  | "nullifier_spent"
  | "duplicate_commitment"
  | "simulation_failed"
  | "rate_limited"
  | "out_of_range"
  | "unavailable";

const REFUSALS: Record<Refusal, string> = {
  malformed_request: "it could not read the request",
  unsupported_asset: "it does not serve this asset",
  fee_too_low: "the fee is below its current quote",
  expired: "the quote expired before it was sent",
  unknown_root: "the proof refers to a pool state that is too old",
  nullifier_spent: "one of the notes was already spent",
  duplicate_commitment: "an output of this spend is already in the pool",
  simulation_failed: "the network would reject the transaction, for example because the price moved below your minimum",
  rate_limited: "too many requests, wait a moment",
  out_of_range: "it has not indexed that far yet",
  unavailable: "not available right now",
};

export class Unreachable extends Error {
  constructor(readonly service: ServiceName) {
    super(`The ${service} did not answer.`);
  }
}

export const RECONNECTING = "Reconnecting to Stellar";
export const RECONNECT_MILLISECONDS = 3_000;

export const isOutage = (error: unknown): boolean => error instanceof Unreachable && error.service === "Stellar RPC";

export class Refused extends Error {
  constructor(
    readonly service: ServiceName,
    readonly code: Refusal,
  ) {
    super(code === "unavailable" ? `The ${service} is ${REFUSALS[code]}.` : `The ${service} refused: ${REFUSALS[code]}.`);
  }
}

export const isUnavailable = (error: unknown): boolean => error instanceof Refused && error.code === "unavailable";

export class Malformed extends Error {
  constructor(readonly service: ServiceName) {
    super(`The ${service} sent an answer this app does not understand.`);
  }
}

export class NotLanded extends Error {}

export const isRefusal = (value: unknown): value is Refusal => typeof value === "string" && Object.hasOwn(REFUSALS, value);

export const messageOf = (error: unknown): string => {
  const message = error instanceof Error ? error.message : String(error);
  return message.charAt(0).toUpperCase() + message.slice(1);
};
