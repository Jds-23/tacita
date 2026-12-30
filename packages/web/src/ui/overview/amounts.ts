import { formatUnits } from "../../amount";
import type { Asset } from "../../config";
import type { Gap, Reading } from "./usePublicBalances";

const SHOWN_DECIMALS = 4;
export const HIDDEN_AMOUNT = "••••";

const GAP_TEXT: Readonly<Record<Gap, string>> = {
  reading: "Reading…",
  failed: "Could not be read",
  unread: "Not read yet",
};

export type Show = (units: Reading, asset: Asset) => string;

export const shower =
  (isHidden: boolean): Show =>
  (units, asset) => {
    if (typeof units !== "bigint") return GAP_TEXT[units];
    return isHidden ? HIDDEN_AMOUNT : formatUnits(units, asset, SHOWN_DECIMALS);
  };

export const notCurrentText = (ledger: number): string => (ledger > 0 ? `Not current, from ledger ${ledger}` : "Not read from the pool yet");
