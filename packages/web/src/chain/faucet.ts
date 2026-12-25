import { StrKey } from "@stellar/stellar-sdk";
import { assets, contracts, endpoints, network } from "../config";
import { Malformed } from "../errors";
import { requestJson } from "./http";

const POSITIVE_AMOUNT = /^[1-9]\d*$/;
const TRANSACTION = /^[0-9a-f]{64}$/;
const url = `${endpoints.faucet}/v1/faucet`;

export interface FaucetStatus {
  readonly network: string;
  readonly pool: string;
  readonly account: string;
  readonly asset: number;
  readonly amount: string;
  readonly remaining: number;
}

function isStatus(value: unknown): value is FaucetStatus {
  const status = value as Partial<FaucetStatus> | null;
  return (
    typeof status?.account === "string" &&
    StrKey.isValidEd25519PublicKey(status.account) &&
    typeof status.amount === "string" &&
    POSITIVE_AMOUNT.test(status.amount) &&
    assets.some(({ id }) => id === status.asset) &&
    Number.isInteger(status.remaining)
  );
}

export async function fetchFaucet(): Promise<FaucetStatus> {
  const status = await requestJson("faucet", url);
  if (!isStatus(status)) throw new Malformed("faucet");
  if (status.network !== network.id || status.pool !== contracts.pool) throw new Error("The faucet serves another pool.");
  if (status.remaining <= 0) throw new Error("The faucet has nothing left to give right now. Try again later.");
  return status;
}

export async function requestFunds(asset: number, inner: string): Promise<string> {
  const answer = (await requestJson("faucet", url, { asset, inner })) as { transaction?: unknown } | null;
  const transaction = answer?.transaction;
  if (typeof transaction !== "string" || !TRANSACTION.test(transaction)) throw new Malformed("faucet");
  return transaction;
}
