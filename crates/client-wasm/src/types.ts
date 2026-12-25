export type Hex = string;
export type Amount = string;

export interface PoolConfig {
  network_id: Hex;
  pool: string;
  verifier: string;
}

export interface PoolSpend {
  proof: Hex;
  root: Hex;
  nullifiers: [Hex, Hex];
  commitments: [Hex, Hex];
  withdrawal: Amount;
  asset: number;
  expiry_ledger: number;
  relayer: string;
  fee: Amount;
}

export interface PoolOrder {
  adapter: string;
  asset_out: number;
  minimum_out: Amount;
  inner_out: Hex;
  route: Hex;
}

export type SpendCall =
  | { operation: "transfer"; spend: PoolSpend; envelopes: [Hex, Hex] }
  | { operation: "withdraw"; spend: PoolSpend; recipient: string }
  | { operation: "swap"; spend: PoolSpend; order: PoolOrder };

export interface DepositCall {
  asset: number;
  amount: Amount;
  inner: Hex;
}

export interface PreparedDeposit {
  counter: number;
  call: DepositCall;
}

export type PoolEvent = { first_leaf: number; ledger: number; transaction: Hex } & (
  | { operation: "deposit"; asset: number; amount: Amount; inner: Hex; commitment: Hex }
  | { operation: "transfer"; nullifiers: [Hex, Hex]; commitments: [Hex, Hex]; envelopes: [Hex, Hex] }
  | {
      operation: "withdraw";
      nullifiers: [Hex, Hex];
      commitments: [Hex, Hex];
      asset: number;
      withdrawal: Amount;
      fee: Amount;
      recipient: string;
    }
  | {
      operation: "swap";
      nullifiers: [Hex, Hex];
      commitments: [Hex, Hex, Hex];
      asset_in: number;
      asset_out: number;
      withdrawal: Amount;
      fee: Amount;
      got: Amount;
      inner_out: Hex;
    }
);

export interface Batch {
  events: PoolEvent[];
  next_index: number;
  root: Hex;
  ledger: number;
}

export interface Balance {
  asset: number;
  available: Amount;
  pending: Amount;
}

export interface PendingSpend {
  id: Hex;
  nullifiers: [Hex, Hex];
  commitments: [Hex, Hex];
  expiry_ledger: number;
}

export type Hold = { kind: "clear" } | { kind: "undated" } | { kind: "until"; ledger: number };

export interface Pending {
  spends: PendingSpend[];
  deposits: [number, number][];
  used_first: Hex[];
  hold: Hold;
}

export type Intent = { kind: "new" } | { kind: "separate" } | { kind: "retry"; id: Hex };

export type SpendStatus =
  | { kind: "confirmed" | "contradicted"; ledger: number; transaction: Hex; first_leaf: number }
  | { kind: "unresolved"; expiry_ledger: number }
  | { kind: "expired" }
  | { kind: "replaced" };

export type FailureCode =
  | "wrong_pool"
  | "old_address"
  | "invalid_address"
  | "unresolved"
  | "restored"
  | "unknown_retry"
  | "expiry_too_far"
  | "notes_reserved"
  | "needs_consolidation"
  | "insufficient";

export interface Terms {
  relayer: string;
  fee: Amount;
  expiry_ledger: number;
  intent?: Intent;
}

export interface SwapOrder {
  adapter: string;
  asset_out: number;
  minimum_out: Amount;
  route: Hex;
}

export type Funding =
  | { kind: "ready" }
  | { kind: "consolidate"; transfers: number }
  | { kind: "insufficient"; available: Amount };

export type HistoryEntry = { ledger: number; transaction: Hex; first_leaf: number } & (
  | { kind: "deposited"; asset: number; amount: Amount }
  | { kind: "received"; asset: number; amount: Amount; memo: string }
  | { kind: "sent"; asset: number; amount: Amount; recipient_prefix: Hex }
  | { kind: "consolidated"; asset: number; amount: Amount }
  | { kind: "withdrawn"; asset: number; withdrawal: Amount; fee: Amount; recipient: string }
  | {
      kind: "swapped";
      asset_in: number;
      asset_out: number;
      withdrawal: Amount;
      fee: Amount;
      got: Amount;
    }
  | { kind: "unresolved"; asset: number; spent: Amount }
);
