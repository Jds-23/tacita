import { scValToNative, type xdr } from "@stellar/stellar-sdk";
import { Malformed } from "../errors";
import type { PoolEvent } from "../wasm/client_wasm.js";

const OPERATIONS = ["deposit", "transfer", "withdraw", "swap"] as const;

type Operation = (typeof OPERATIONS)[number];

interface RawEvent {
  readonly ledger: number;
  readonly txHash: string;
  readonly topic: xdr.ScVal[];
  readonly value: xdr.ScVal;
}

export const toHex = (bytes: Uint8Array): string => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

class Fields {
  readonly #values: Record<string, unknown>;

  constructor(value: unknown) {
    if (typeof value !== "object" || value === null) throw new Malformed("Stellar RPC");
    this.#values = value as Record<string, unknown>;
  }

  hex(name: string): string {
    return this.#hex(this.#values[name]);
  }

  list<Values extends string[]>(name: string, length: Values["length"]): Values {
    const values = this.#values[name];
    if (!Array.isArray(values) || values.length !== length) throw new Malformed("Stellar RPC");
    return values.map((value) => this.#hex(value)) as Values;
  }

  amount(name: string): string {
    const value = this.#values[name];
    if (typeof value !== "bigint") throw new Malformed("Stellar RPC");
    return value.toString();
  }

  number(name: string): number {
    const value = this.#values[name];
    if (typeof value !== "number") throw new Malformed("Stellar RPC");
    return value;
  }

  text(name: string): string {
    const value = this.#values[name];
    if (typeof value !== "string") throw new Malformed("Stellar RPC");
    return value;
  }

  #hex(value: unknown): string {
    if (!(value instanceof Uint8Array)) throw new Malformed("Stellar RPC");
    return toHex(value);
  }
}

function topicAsset(topics: unknown[], position: number): number {
  const asset = topics[position];
  if (typeof asset !== "number") throw new Malformed("Stellar RPC");
  return asset;
}

export function decodeEvent(raw: RawEvent): PoolEvent | undefined {
  const [name, ...topics] = raw.topic.map((topic) => scValToNative(topic) as unknown);
  const operation = OPERATIONS.find((known) => known === name) as Operation | undefined;
  if (!operation) return undefined;
  const fields = new Fields(scValToNative(raw.value));
  const origin = { first_leaf: fields.number("first_index"), ledger: raw.ledger, transaction: raw.txHash };
  if (operation === "deposit") {
    return {
      ...origin,
      operation,
      asset: topicAsset(topics, 0),
      amount: fields.amount("amount"),
      inner: fields.hex("inner"),
      commitment: fields.hex("commitment"),
    };
  }
  const nullifiers = fields.list<[string, string]>("nullifiers", 2);
  if (operation === "swap") {
    return {
      ...origin,
      operation,
      nullifiers,
      commitments: fields.list<[string, string, string]>("commitments", 3),
      asset_in: topicAsset(topics, 0),
      asset_out: topicAsset(topics, 1),
      withdrawal: fields.amount("withdrawal"),
      fee: fields.amount("fee"),
      got: fields.amount("got"),
      inner_out: fields.hex("inner_out"),
    };
  }
  const spent = { ...origin, nullifiers, commitments: fields.list<[string, string]>("commitments", 2) };
  if (operation === "transfer") return { ...spent, operation, envelopes: fields.list<[string, string]>("envelopes", 2) };
  return {
    ...spent,
    operation,
    asset: topicAsset(topics, 0),
    withdrawal: fields.amount("withdrawal"),
    fee: fields.amount("fee"),
    recipient: fields.text("recipient"),
  };
}
