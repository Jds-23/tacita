import { nativeAsset } from "../../config";
import type { Intent } from "../../operation";
import type { DisposableAccount } from "../../wallet/protocol";
import { type Known, isPresent } from "../accountStates";

export const PUBLIC_SOURCE = "public";
export const PRIVATE_SOURCE = "private";
export const TILES = "source";

const FEE_ALLOWANCE = 10n ** BigInt(nativeAsset.decimals - 1);

export type Source = { readonly kind: "public" } | { readonly kind: "private" } | { readonly kind: "disposable"; readonly account: DisposableAccount };

export type ShieldSource = Exclude<Source, { kind: "private" }>;

export function sourceOf(detail: string, accounts: readonly DisposableAccount[]): Source | undefined {
  if (detail === PUBLIC_SOURCE) return { kind: "public" };
  if (detail === PRIVATE_SOURCE) return { kind: "private" };
  const account = accounts.find(({ address }) => address === detail);
  return account && { kind: "disposable", account };
}

export function spendable(state: Known): bigint | undefined {
  if (!isPresent(state)) return undefined;
  const free = state.balance - state.reserve - FEE_ALLOWANCE;
  return free > 0n ? free : 0n;
}

export const shieldIntent = (source: ShieldSource, asset: number, units: bigint, publicAccount: string): Intent =>
  source.kind === "public" ? { kind: "deposit", asset, units, account: publicAccount } : { kind: "shield", asset, units, account: source.account.address };
