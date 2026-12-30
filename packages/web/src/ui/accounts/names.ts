import type { DisposableAccount } from "../../wallet/protocol";
import { type Known, isPresent } from "../accountStates";

export const ADDRESS_LENGTH = 8;
export const NEW_DETAIL = "new";

export const accountName = ({ index }: DisposableAccount): string => `Account ${index + 1}`;

export function statusText(state: Known): string {
  if (state === undefined) return "Reading";
  if (state === "failed") return "Not read";
  return isPresent(state) ? "Active" : "Not funded";
}

export const detailOf = ({ index }: DisposableAccount): string => String(index + 1);
