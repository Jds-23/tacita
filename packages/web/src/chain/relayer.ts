import { StrKey } from "@stellar/stellar-sdk";
import { endpoints } from "../config";
import { Malformed } from "../errors";
import type { SpendCall, Terms } from "../wasm/client_wasm.js";
import { requestJson } from "./http";

const MINIMUM_EXPIRY_LEDGERS = 6;
const MAXIMUM_EXPIRY_LEDGERS = 720;
const CANONICAL_AMOUNT = /^(0|[1-9]\d*)$/;
const TRANSACTION = /^[0-9a-f]{64}$/;

export type QuoteRequest = { operation: "transfer" } | { operation: "withdraw" | "swap"; asset: number };

export const isExpiryUsable = (expiry: number, ledger: number): boolean =>
  expiry >= ledger + MINIMUM_EXPIRY_LEDGERS && expiry <= ledger + MAXIMUM_EXPIRY_LEDGERS;

export async function fetchTerms(request: QuoteRequest, ledger: number): Promise<Terms> {
  const answer = (await requestJson("relayer", `${endpoints.relayer}/v1/quote`, request)) as Partial<Terms> | null;
  const { relayer, fee, expiry_ledger: expiry } = answer ?? {};
  const isValid =
    typeof relayer === "string" &&
    (StrKey.isValidEd25519PublicKey(relayer) || StrKey.isValidContract(relayer)) &&
    typeof fee === "string" &&
    CANONICAL_AMOUNT.test(fee) &&
    (request.operation !== "transfer" || fee === "0") &&
    Number.isInteger(expiry);
  if (!isValid || expiry === undefined) throw new Malformed("relayer");
  if (!isExpiryUsable(expiry, ledger)) throw new Error("The relayer quoted an expiry this app does not accept.");
  return { relayer, fee, expiry_ledger: expiry };
}

export async function submitSpend(call: SpendCall): Promise<string> {
  const answer = (await requestJson("relayer", `${endpoints.relayer}/v1/submit`, call)) as { transaction?: unknown } | null;
  const transaction = answer?.transaction;
  if (typeof transaction !== "string" || !TRANSACTION.test(transaction)) throw new Malformed("relayer");
  return transaction;
}
