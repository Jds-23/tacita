import { type Asset, assets, nativeAsset } from "../../config";
import type { DisposableAccount, Snapshot } from "../../wallet/protocol";
import { type Known, isPresent } from "../accountStates";
import { availableOf, pendingOf } from "../pages/page";
import type { Price } from "./usePrice";
import type { PublicBalances, Reading } from "./usePublicBalances";

export type Place = "private" | "public" | "disposable";

export interface Holding {
  readonly place: Place;
  readonly asset: Asset;
  readonly units: Reading;
  readonly pending: bigint;
  readonly note: string;
}

export const PLACE_NAMES: Readonly<Record<Place, string>> = {
  private: "Private",
  public: "Public account",
  disposable: "Disposable accounts",
};

const PERCENT = 100;
const SHARE_SCALE = 10_000n;

export const otherAssets = assets.filter(({ id }) => id !== nativeAsset.id);
export const pricedAsset: Asset = otherAssets[0] ?? nativeAsset;

function disposableUnits(accounts: readonly DisposableAccount[], states: Readonly<Record<string, Known>>): Reading {
  let total = 0n;
  let gap: Reading | undefined;
  for (const { address } of accounts) {
    const state = states[address];
    if (state === "failed") return "failed";
    if (state === undefined) gap = "reading";
    else if (isPresent(state)) total += state.balance;
  }
  return gap ?? total;
}

export function holdingsOf(
  snapshot: Snapshot,
  publicAccount: string,
  publicBalances: PublicBalances["byAsset"],
  states: Readonly<Record<string, Known>>,
): Holding[] {
  const sealed = assets.map((asset): Holding => ({
    place: "private",
    asset,
    units: snapshot.ledger > 0 ? availableOf(snapshot, asset.id) : "unread",
    pending: pendingOf(snapshot, asset.id),
    note: "",
  }));
  const open = publicAccount
    ? assets.map((asset): Holding => {
        const { units, note } = publicBalances[asset.id] ?? { units: "reading" as const, note: "" };
        return { place: "public", asset, units, note, pending: 0n };
      })
    : [];
  const disposable: Holding = {
    place: "disposable",
    asset: nativeAsset,
    units: disposableUnits(
      snapshot.accounts.filter(({ address }) => address !== publicAccount),
      states,
    ),
    pending: 0n,
    note: "",
  };
  return [...sealed, ...open, disposable];
}

export function unitsOfAsset(holdings: readonly Holding[], asset: Asset): Reading {
  let total = 0n;
  let gap: Reading | undefined;
  for (const holding of holdings) {
    if (holding.asset.id !== asset.id) continue;
    if (typeof holding.units === "bigint") total += holding.units;
    else if (holding.units !== "reading" || gap === undefined) gap = holding.units;
  }
  return gap ?? total;
}

export function valueOf({ asset, units }: Holding, holdings: readonly Holding[], price: Price): bigint | undefined {
  if (typeof units !== "bigint") return undefined;
  if (asset.id === nativeAsset.id || units === 0n) return units;
  const whole = unitsOfAsset(holdings, asset);
  return price.kind === "ready" && typeof whole === "bigint" && whole > 0n ? (units * price.output) / whole : undefined;
}

export function totalOf(holdings: readonly Holding[], price: Price): bigint | undefined {
  const native = unitsOfAsset(holdings, nativeAsset);
  if (typeof native !== "bigint") return undefined;
  if (otherAssets.length === 0) return native;
  const other = unitsOfAsset(holdings, pricedAsset);
  if (typeof other !== "bigint" || price.kind !== "ready") return undefined;
  return native + price.output;
}

export function sumOf(values: readonly (bigint | undefined)[]): bigint | undefined {
  let total = 0n;
  for (const value of values) {
    if (value === undefined) return undefined;
    total += value;
  }
  return total;
}

export const shareOf = (value: bigint | undefined, total: bigint | undefined): number | undefined =>
  value === undefined || total === undefined || total === 0n ? undefined : Number((value * SHARE_SCALE) / total) / Number(SHARE_SCALE);

export function percentText(share: number): string {
  if (share > 0 && share < 1 / PERCENT) return "<1%";
  if (share < 1 && share > 1 - 1 / PERCENT) return ">99%";
  return `${Math.round(share * PERCENT)}%`;
}
