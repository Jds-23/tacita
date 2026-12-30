import { DepositForm, WithdrawForm } from "../Forms";
import { FormPage } from "./FormPage";
import type { PageProps } from "./page";

export type Direction = "shield" | "unshield";

export function Shield({ direction, ...props }: PageProps & { direction: Direction }) {
  return direction === "shield" ? <FormPage {...props} kind="deposit" Form={DepositForm} /> : <FormPage {...props} kind="withdraw" Form={WithdrawForm} />;
}
