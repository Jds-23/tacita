import "../../styles/accounts.css";
import { AccountDetail } from "../accounts/AccountDetail";
import { AccountList } from "../accounts/AccountList";
import { CreateAccount } from "../accounts/CreateAccount";
import { NEW_DETAIL, detailOf } from "../accounts/names";
import type { PageProps } from "./page";

export function Accounts({ session, snapshot, detail, isCurrent, onReview }: PageProps) {
  if (detail === NEW_DETAIL) return <CreateAccount session={session} />;
  const account = snapshot.accounts.find((known) => detailOf(known) === detail);
  if (account) return <AccountDetail key={account.address} account={account} session={session} snapshot={snapshot} onReview={onReview} />;
  return <AccountList snapshot={snapshot} isCurrent={isCurrent} isUnknownDetail={detail !== ""} />;
}
