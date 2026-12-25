export type ServiceName = "relayer" | "indexer" | "Stellar RPC";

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
  unavailable: "it is not available right now",
};

export class Unreachable extends Error {
  constructor(readonly service: ServiceName) {
    super(`The ${service} did not answer.`);
  }
}

export class Refused extends Error {
  constructor(
    readonly service: ServiceName,
    readonly code: Refusal,
  ) {
    super(`The ${service} refused: ${REFUSALS[code]}.`);
  }
}

export class Malformed extends Error {
  constructor(readonly service: ServiceName) {
    super(`The ${service} sent an answer this app does not understand.`);
  }
}

export class NotLanded extends Error {}

export class OutcomeUnknown extends Error {
  constructor(
    readonly expiryLedger: number,
    readonly transaction?: string,
  ) {
    super(
      `The transaction was handed over, but its result is not known. It can still land until ledger ${expiryLedger}. ` +
        "The notes stay reserved until then, so nothing can be spent twice.",
    );
  }
}

export const isRefusal = (value: unknown): value is Refusal => typeof value === "string" && Object.hasOwn(REFUSALS, value);

export const messageOf = (error: unknown): string => {
  const message = error instanceof Error ? error.message : String(error);
  return message.charAt(0).toUpperCase() + message.slice(1);
};
