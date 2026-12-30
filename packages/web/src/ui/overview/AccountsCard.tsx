import { shorten } from "../../disclosure";
import type { DisposableAccount } from "../../wallet/protocol";
import { detailOf } from "../accounts/names";
import { type Known, balanceText } from "../accountStates";
import { PublicChoice, publicName } from "../AccountPicker";
import { ExplorerLink } from "../common";
import { hrefOf } from "../route";
import { HIDDEN_AMOUNT } from "./amounts";

const SHOWN_ACCOUNTS = 3;
const ADDRESS_LENGTH = 6;

interface AccountsCardProps {
  readonly accounts: readonly DisposableAccount[];
  readonly states: Readonly<Record<string, Known>>;
  readonly publicAccount: string;
  readonly builtIn: string;
  readonly isHidden: boolean;
  readonly onPublicAccount: (address: string) => void;
}

export function AccountsCard({ accounts, states, publicAccount, builtIn, isHidden, onPublicAccount }: AccountsCardProps) {
  const newest = accounts.slice(-SHOWN_ACCOUNTS).reverse();
  return (
    <section className="card accounts-card" aria-labelledby="accounts-title">
      <h2 id="accounts-title" className="card-title">
        Accounts
      </h2>
      <ul>
        <li>
          <div>
            <strong>Public account</strong>
            <ExplorerLink kind="account" id={publicAccount}>
              <code>{shorten(publicAccount, ADDRESS_LENGTH)}</code>
            </ExplorerLink>
            <span className="hint">{publicName(publicAccount, builtIn)}</span>
          </div>
          <PublicChoice account={publicAccount} builtIn={builtIn} onAccount={onPublicAccount} />
        </li>
        {newest.map((account) => {
          const { index, address } = account;
          const state = states[address];
          return (
            <li key={address}>
              <div>
                <strong>
                  <a href={hrefOf("accounts", detailOf(account))}>Account {index + 1}</a>
                </strong>
                <span className="hint">{isHidden && typeof state === "object" ? HIDDEN_AMOUNT : balanceText(state)}</span>
              </div>
              <a className="button secondary" href={hrefOf("accounts", detailOf(account))}>
                Fund<span className="visually-hidden"> Account {index + 1}</span>
              </a>
            </li>
          );
        })}
      </ul>
      {accounts.length > newest.length && <a href={hrefOf("accounts")}>All {accounts.length} accounts</a>}
      <a className="button quiet new-account" href={hrefOf("accounts", "new")}>
        + New account
      </a>
    </section>
  );
}
