import { AmountError, parseAmount } from "../amount";
import { isStellarAddress } from "../chain/stellar";
import { assetById, assets } from "../config";
import type { Intent } from "../operation";

export type FormKind = Exclude<Intent["kind"], "faucet" | "fund" | "shield">;

const MEMO_BYTES = 36;

export interface Draft {
  readonly kind: FormKind;
  readonly asset: number;
  readonly amount: string;
  readonly assetOut: number;
  readonly toleranceBasisPoints: number;
  readonly recipient: string;
  readonly recipientId: string;
  readonly payee: string;
  readonly memo: string;
  readonly account: string;
}

export const TOLERANCES = [50, 100, 300] as const;

export const otherAsset = (asset: number): number => assets.find(({ id }) => id !== asset)?.id ?? asset;

export const emptyDraft = (kind: FormKind): Draft => {
  const [first] = assets;
  if (!first) throw new Error("the deployment lists no assets");
  return {
    kind,
    asset: first.id,
    amount: "",
    assetOut: otherAsset(first.id),
    toleranceBasisPoints: TOLERANCES[1],
    recipient: "",
    recipientId: "",
    payee: "",
    memo: "",
    account: "",
  };
};

export function draftUnits(draft: Draft): bigint {
  try {
    return parseAmount(draft.amount, assetById(draft.asset));
  } catch (error) {
    if (error instanceof AmountError) return 0n;
    throw error;
  }
}

export function toIntent(draft: Draft): Intent {
  const base = { asset: draft.asset, units: draftUnits(draft) };
  switch (draft.kind) {
    case "deposit":
      return { ...base, kind: "deposit", account: draft.account };
    case "transfer":
      return { ...base, kind: "transfer", recipient: draft.recipient, recipientId: draft.recipientId, memo: draft.memo };
    case "withdraw":
      return { ...base, kind: "withdraw", recipient: draft.payee.trim() };
    case "swap":
      return { ...base, kind: "swap", assetOut: draft.assetOut, toleranceBasisPoints: draft.toleranceBasisPoints };
  }
}

export function draftProblem(draft: Draft, available: bigint, ownId: string): string | undefined {
  try {
    const units = parseAmount(draft.amount, assetById(draft.asset));
    if (draft.kind !== "deposit" && units > available) return "Your sealed balance does not cover this amount.";
  } catch (error) {
    if (error instanceof AmountError) return error.message;
    throw error;
  }
  if (draft.kind === "deposit" && !draft.account) return "Connect the Stellar account that pays.";
  if (draft.kind === "transfer") {
    if (!draft.recipientId) return "Enter the recipient's full private address.";
    if (draft.recipientId === ownId) return "This is your own address.";
    if (new TextEncoder().encode(draft.memo).length > MEMO_BYTES) return `The memo is longer than ${MEMO_BYTES} bytes.`;
  }
  if (draft.kind === "withdraw" && !isStellarAddress(draft.payee.trim())) return "Enter a Stellar address that starts with G or C.";
  return undefined;
}
