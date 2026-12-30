import type { Intent } from "../../operation";
import type { DisposableAccount } from "../../wallet/protocol";
import { detailOf } from "../accounts/names";

export const PUBLIC_SOURCE = "public";
export const PRIVATE_SOURCE = "private";
export const TILES = "source";

export type Source = { readonly kind: "public" } | { readonly kind: "private" } | { readonly kind: "disposable"; readonly account: DisposableAccount };

export type ShieldSource = Exclude<Source, { kind: "private" }>;

export function sourceOf(detail: string, accounts: readonly DisposableAccount[]): Source | undefined {
  if (detail === PUBLIC_SOURCE) return { kind: "public" };
  if (detail === PRIVATE_SOURCE) return { kind: "private" };
  const account = accounts.find((known) => detailOf(known) === detail);
  return account && { kind: "disposable", account };
}

export const shieldIntent = (source: ShieldSource, asset: number, units: bigint, publicAccount: string): Intent =>
  source.kind === "public" ? { kind: "deposit", asset, units, account: publicAccount } : { kind: "shield", asset, units, account: source.account.address };
