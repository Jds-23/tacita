import { useEffect, useState } from "react";
import { describe } from "../../amount";
import { accountState, publicBalance } from "../../chain/stellar";
import { assets, nativeAsset } from "../../config";
import { NotLanded } from "../../errors";
import { isPresent, type Known } from "../accountStates";
import { spendable } from "./source";

export type PublicFunds = Readonly<Record<number, Known>>;

export function usePublicFunds(owner: string, ledger: number): PublicFunds {
  const [read, setRead] = useState<{ readonly owner: string; readonly funds: PublicFunds }>({ owner, funds: {} });
  useEffect(() => {
    if (!owner) return;
    let isCurrent = true;
    const store = (asset: number, state: Known): void => {
      if (!isCurrent) return;
      setRead((previous) => {
        const funds = previous.owner === owner ? previous.funds : {};
        return { owner, funds: { ...funds, [asset]: state === "failed" ? (funds[asset] ?? state) : state } };
      });
    };
    for (const asset of assets) {
      const reading: Promise<Known> =
        asset.id === nativeAsset.id
          ? accountState(owner).then((state) => state ?? "missing")
          : publicBalance(owner, asset).then((balance) => ({ balance, reserve: 0n }));
      reading.then(
        (state) => store(asset.id, state),
        (error: unknown) => store(asset.id, error instanceof NotLanded ? "missing" : "failed"),
      );
    }
    return () => {
      isCurrent = false;
    };
  }, [owner, ledger]);
  return read.owner === owner ? read.funds : {};
}

export const heldOf = (state: Known): bigint | undefined => (isPresent(state) ? state.balance : undefined);

export const movableOf = (state: Known, asset: number): bigint | undefined => (asset === nativeAsset.id ? spendable(state) : heldOf(state));

export function fundsText(state: Known, asset: number): string {
  const code = assets.find(({ id }) => id === asset)?.code ?? "";
  if (state === undefined) return `${code}: reading…`;
  if (state === "failed") return `${code}: could not be read`;
  return state === "missing" ? `${code}: not held yet` : describe(state.balance, asset, false);
}
