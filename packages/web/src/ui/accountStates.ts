import { useEffect, useState } from "react";
import { describe } from "../amount";
import { type AccountState, accountState } from "../chain/stellar";
import { nativeAsset } from "../config";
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

export function balanceText(state: Known): string {
  if (state === undefined) return "Reading…";
  if (state === "failed") return "Could not be read";
  return state === "missing" ? "Not funded yet" : describe(state.balance, nativeAsset.id, false);
}
