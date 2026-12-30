import type { ReactNode } from "react";
import { describe } from "../../amount";
import { hasWalletConnect, nativeAsset } from "../../config";
import { shorten } from "../../disclosure";
import type { DisposableAccount, Snapshot } from "../../wallet/protocol";
import { type Known, balanceText, isPresent, useAccountStates } from "../accountStates";
import { Problem } from "../common";
import { LinkIcon } from "../icons";
import { availableOf } from "../pages/page";
import { hrefOf } from "../route";
import { ADDRESS_LENGTH, NEW_DETAIL, accountName, detailOf, statusText } from "./names";

const CONNECT_PAGE = "./connect.html";
const IS_EXACT = false;

const isWithoutBalance = (state: Known): boolean => state === "missing" || (isPresent(state) && state.balance === 0n);

const counted = (count: number): string => (count === 1 ? "1 account" : `${count} accounts`);

function Totals({ accounts, states, snapshot, isCurrent }: { accounts: readonly DisposableAccount[]; states: Readonly<Record<string, Known>>; snapshot: Snapshot; isCurrent: boolean }) {
  const all = accounts.map(({ address }) => states[address]);
  const present = all.filter(isPresent);
  const reading = all.filter((state) => state === undefined).length;
  const failed = all.filter((state) => state === "failed").length;
  const unread = reading + failed;
  const isUnknown = accounts.length > 0 && unread === accounts.length;
  const sum = (units: bigint[]): string => (isUnknown ? (failed > 0 ? "Could not be read" : "Reading…") : describe(units.reduce((total, unit) => total + unit, 0n), nativeAsset.id, IS_EXACT));
  return (
    <section className="account-grid" aria-label="Totals">
      <div className="account-total">
        <span className="field-label">In disposable accounts</span>
        <strong>{sum(present.map(({ balance }) => balance))}</strong>
        {reading > 0 && <span className="hint">{counted(reading)} still being read, not in this total.</span>}
        {failed > 0 && <span className="hint">{counted(failed)} could not be read, not in this total.</span>}
      </div>
      <div>
        <span className="field-label">With a balance</span>
        <strong>{isUnknown ? "Not known yet" : present.filter(({ balance }) => balance > 0n).length}</strong>
        {!isUnknown && unread > 0 && <span className="hint">{counted(unread)} not counted</span>}
      </div>
      <div>
        <span className="field-label">Kept as reserve by Stellar</span>
        <strong>{sum(present.map(({ reserve }) => reserve))}</strong>
        {!isUnknown && unread > 0 && <span className="hint">{counted(unread)} not counted</span>}
      </div>
      <div className="account-wide">
        <span className="field-label">Sealed, ready to fund an account</span>
        <strong>{snapshot.ledger > 0 ? describe(availableOf(snapshot, nativeAsset.id), nativeAsset.id, IS_EXACT) : "Not read yet"}</strong>
        {!isCurrent && snapshot.ledger > 0 && <span className="hint">Not current, from ledger {snapshot.ledger}</span>}
      </div>
    </section>
  );
}

interface CardsProps {
  readonly accounts: readonly DisposableAccount[];
  readonly states: Readonly<Record<string, Known>>;
  readonly label: string;
  readonly children?: ReactNode;
}

function Cards({ accounts, states, label, children }: CardsProps) {
  return (
    <ul className="account-cards" aria-label={label}>
      {accounts.map((account) => (
        <li key={account.address}>
          <a className="account-card" data-account={account.address} href={hrefOf("accounts", detailOf(account))}>
            <span className="account-card-head">
              <strong>{accountName(account)}</strong>
              <span className="pill">{statusText(states[account.address])}</span>
            </span>
            <code>{shorten(account.address, ADDRESS_LENGTH)}</code>
            <span className="account-balance">{balanceText(states[account.address])}</span>
          </a>
        </li>
      ))}
      {children}
    </ul>
  );
}

interface AccountListProps {
  readonly snapshot: Snapshot;
  readonly isCurrent: boolean;
  readonly isUnknownDetail: boolean;
}

export function AccountList({ snapshot, isCurrent, isUnknownDetail }: AccountListProps) {
  const { accounts, ledger } = snapshot;
  const states = useAccountStates(accounts, ledger);
  const newest = [...accounts].reverse();
  const held = newest.filter(({ address }) => !isWithoutBalance(states[address]));
  const empty = newest.filter(({ address }) => isWithoutBalance(states[address]));
  return (
    <div className="accounts-page">
      {isUnknownDetail && <Problem>No account with this number is in this wallet. Here are your accounts.</Problem>}
      <Totals accounts={accounts} states={states} snapshot={snapshot} isCurrent={isCurrent} />
      <p>
        A normal Stellar account with no link to you on chain. Fund it from your sealed balance, use it anywhere on Stellar, then shield what is left. <strong>The account itself is public.</strong>
      </p>
      <section className="account-section" aria-labelledby="account-list-title">
        <h2 id="account-list-title">Disposable accounts {held.length}</h2>
        <Cards accounts={held} states={states} label="Your disposable accounts">
          <li>
            <a className="account-card account-new" href={hrefOf("accounts", NEW_DETAIL)}>
              + Create new account
            </a>
          </li>
        </Cards>
      </section>
      {empty.length > 0 && (
        <details className="account-empty">
          <summary>Accounts with no balance {empty.length}</summary>
          <Cards accounts={empty} states={states} label="Accounts with no balance" />
        </details>
      )}
      {hasWalletConnect && accounts.length > 0 && (
        <div>
          <a className="connect-wallet-link" href={CONNECT_PAGE} target="_blank" rel="noreferrer noopener">
            Connect to an app
            <LinkIcon />
            <span className="visually-hidden">, opens a new tab</span>
          </a>
          <p className="hint">Use an account in another Stellar app, through WalletConnect.</p>
        </div>
      )}
    </div>
  );
}
