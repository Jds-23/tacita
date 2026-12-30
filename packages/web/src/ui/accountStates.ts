import { useEffect, useState } from "react";
import { describe } from "../amount";
import { type AccountState, accountState, publicBalance } from "../chain/stellar";
import { assetById, nativeAsset } from "../config";
import { NotLanded } from "../errors";
import type { DisposableAccount } from "../wallet/protocol";

export type Known = AccountState | "missing" | "failed" | undefined;

export function useAccountStates(accounts: readonly DisposableAccount[], ledger: number): Readonly<Record<string, Known>> {
  const [states, setStates] = useState<Readonly<Record<string, Known>>>({});
  useEffect(() => {
    let isCurrent = true;
    for (const { address } of accounts) {
      accountState(address).then(
        (state) => isCurrent && setStates((known) => ({ ...known, [address]: state ?? "missing" })),
        () => isCurrent && setStates((known) => ({ ...known, [address]: known[address] ?? "failed" })),
      );
    }
    return () => {
      isCurrent = false;
    };
  }, [accounts.length, ledger]);
  return states;
}

export const isPresent = (state: Known): state is AccountState => typeof state === "object";

const FEE_ALLOWANCE = 10n ** BigInt(nativeAsset.decimals - 1);

export function spendable(state: Known): bigint | undefined {
  if (!isPresent(state)) return undefined;
  const free = state.balance - state.reserve - FEE_ALLOWANCE;
  return free > 0n ? free : 0n;
}

export function balanceText(state: Known): string {
  if (state === undefined) return "Reading…";
  if (state === "failed") return "Could not be read";
  return state === "missing" ? "Not funded yet" : describe(state.balance, nativeAsset.id, false);
}

export type Holding = bigint | "none" | "failed" | undefined;

export function useHolding(address: string, asset: number, ledger: number, isFunded: boolean): Holding {
  const [holding, setHolding] = useState<Holding>();
  useEffect(() => {
    let isCurrent = true;
    if (isFunded) {
      publicBalance(address, assetById(asset)).then(
        (units) => isCurrent && setHolding(units),
        (error: unknown) => isCurrent && setHolding((known) => (error instanceof NotLanded ? "none" : (known ?? "failed"))),
      );
    }
    return () => {
      isCurrent = false;
    };
  }, [address, asset, ledger, isFunded]);
  return holding;
}
