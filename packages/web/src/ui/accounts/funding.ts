import { AmountError, describe, parseAmount } from "../../amount";
import { nativeAsset } from "../../config";
import type { Intent } from "../../operation";
import { type Known, isPresent } from "../accountStates";

export const FIRST_FUNDING = 5n * 10n ** BigInt(nativeAsset.decimals);
const FEE_ALLOWANCE = 10n ** BigInt(nativeAsset.decimals - 1);

export type Mode = "fund" | "shield";

export interface Choice {
  readonly mode: Mode;
  readonly address: string;
  readonly amount: string;
}

export function spendable(state: Known): bigint {
  if (!isPresent(state)) return 0n;
  const free = state.balance - state.reserve - FEE_ALLOWANCE;
  return free > 0n ? free : 0n;
}

function unitsOf(amount: string): bigint {
  try {
    return parseAmount(amount, nativeAsset);
  } catch (error) {
    if (error instanceof AmountError) return 0n;
    throw error;
  }
}

export const toIntent = ({ mode, address, amount }: Choice): Intent => {
  const base = { asset: nativeAsset.id, units: unitsOf(amount) };
  return mode === "fund" ? { ...base, kind: "fund", recipient: address } : { ...base, kind: "shield", account: address };
};

export function problemOf({ mode, amount }: Choice, sealed: bigint, state: Known): string | undefined {
  try {
    const units = parseAmount(amount, nativeAsset);
    if (mode === "shield") return isPresent(state) && units > state.balance ? "This account does not hold this amount." : undefined;
    if (units > sealed) return "Your sealed balance does not cover this amount.";
    if (!isPresent(state) && units < FIRST_FUNDING) return `Use at least ${describe(FIRST_FUNDING, nativeAsset.id)}, so the account can keep its reserve and pay network fees.`;
    return undefined;
  } catch (error) {
    if (error instanceof AmountError) return error.message;
    throw error;
  }
}
