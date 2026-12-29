import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import { AmountError, describe, parseAmount, plainUnits } from "../amount";
import { type AccountState, accountState } from "../chain/stellar";
import { nativeAsset } from "../config";
import { disclose, shorten } from "../disclosure";
import { messageOf } from "../errors";
import type { Intent } from "../operation";
import type { Session } from "../session";
import type { DisposableAccount, Snapshot } from "../wallet/protocol";
import { CopyButton, ExplorerLink, Problem } from "./common";
import { Envelope } from "./Envelope";
import { SecretDialog } from "./SecretDialog";

const ADDRESS_LENGTH = 8;
const FIRST_FUNDING = 5n * 10n ** BigInt(nativeAsset.decimals);
const FEE_ALLOWANCE = 10n ** BigInt(nativeAsset.decimals - 1);

type Mode = "fund" | "shield";
type Known = AccountState | "missing" | "failed" | undefined;

interface Choice {
  readonly mode: Mode;
  readonly address: string;
  readonly amount: string;
}

function useAccountStates(accounts: readonly DisposableAccount[], ledger: number): Readonly<Record<string, Known>> {
  const [states, setStates] = useState<Readonly<Record<string, Known>>>({});
  useEffect(() => {
    let isCurrent = true;
    for (const { address } of accounts) {
      accountState(address).then(
        (state) => isCurrent && setStates((known) => ({ ...known, [address]: state ?? "missing" })),
        () => isCurrent && setStates((known) => ({ ...known, [address]: known[address] ?? "failed" })),
      );
    }
    return () => {
      isCurrent = false;
    };
  }, [accounts.length, ledger]);
  return states;
}

const isPresent = (state: Known): state is AccountState => typeof state === "object";

function balanceText(state: Known): string {
  if (state === undefined) return "Reading…";
  if (state === "failed") return "Could not be read";
  return state === "missing" ? "Not funded yet" : describe(state.balance, nativeAsset.id, false);
}

function spendable(state: Known): bigint {
  if (!isPresent(state)) return 0n;
  const free = state.balance - state.reserve - FEE_ALLOWANCE;
  return free > 0n ? free : 0n;
}

function unitsOf(amount: string): bigint {
  try {
    return parseAmount(amount, nativeAsset);
  } catch (error) {
    if (error instanceof AmountError) return 0n;
    throw error;
  }
}

const toIntent = ({ mode, address, amount }: Choice): Intent => {
  const base = { asset: nativeAsset.id, units: unitsOf(amount) };
  return mode === "fund" ? { ...base, kind: "fund", recipient: address } : { ...base, kind: "shield", account: address };
};

function problemOf({ mode, amount }: Choice, sealed: bigint, state: Known): string | undefined {
  try {
    const units = parseAmount(amount, nativeAsset);
    if (mode === "shield") return isPresent(state) && units > state.balance ? "This account does not hold this amount." : undefined;
    if (units > sealed) return "Your sealed balance does not cover this amount.";
    if (!isPresent(state) && units < FIRST_FUNDING) return `Use at least ${describe(FIRST_FUNDING, nativeAsset.id)}, so the account can keep its reserve and pay network fees.`;
    return undefined;
  } catch (error) {
    if (error instanceof AmountError) return error.message;
    throw error;
  }
}

interface AccountsProps {
  readonly session: Session;
  readonly snapshot: Snapshot;
  readonly tabs: ReactNode;
  readonly onReview: (intent: Intent) => void;
}

export function Accounts({ session, snapshot, tabs, onReview }: AccountsProps) {
  const { accounts } = snapshot;
  const states = useAccountStates(accounts, snapshot.ledger);
  const [choice, setChoice] = useState<Choice>();
  const [problem, setProblem] = useState<string>();
  const [exported, setExported] = useState<string>();
  const sealed = BigInt(snapshot.balances.find(({ asset }) => asset === nativeAsset.id)?.available ?? "0");
  const choose = (mode: Mode, address: string): void => {
    setProblem(undefined);
    setChoice({ mode, address, amount: "" });
  };
  const create = async (): Promise<void> => {
    setProblem(undefined);
    try {
      const next = await session.worker.call("addAccount");
      session.adopt(next);
      const added = next.accounts.at(-1);
      if (added) choose("fund", added.address);
    } catch (error) {
      setProblem(messageOf(error));
    }
  };
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    if (!choice) return;
    const found = problemOf(choice, sealed, states[choice.address]);
    setProblem(found);
    if (!found) onReview(toIntent(choice));
  };
  const most = choice?.mode === "shield" ? spendable(states[choice.address]) : sealed;
  const shown = choice ?? { mode: "fund", address: "", amount: "" };
  return (
    <>
      <section className="sheet stack" aria-label="Disposable accounts">
        {tabs}
        <p>
          A normal Stellar account with no link to you on chain. Fund it from your sealed balance, use it anywhere on Stellar, then shield what is left. <strong>The account itself is public.</strong>
        </p>
        {accounts.length > 0 && (
          <ul className="accounts" aria-label="Your disposable accounts">
            {[...accounts].reverse().map(({ index, address }) => {
              const state = states[address];
              return (
                <li key={address} data-account={address} data-selected={choice?.address === address}>
                  <div>
                    <strong>Account {index + 1}</strong>
                    <ExplorerLink kind="account" id={address}>
                      <code>{shorten(address, ADDRESS_LENGTH)}</code>
                    </ExplorerLink>
                  </div>
                  <span className="account-balance">{balanceText(state)}</span>
                  <div className="row">
                    <button type="button" className="secondary" aria-pressed={choice?.address === address && choice.mode === "fund"} onClick={() => choose("fund", address)}>
                      Fund
                    </button>
                    <button
                      type="button"
                      className="secondary"
                      disabled={!isPresent(state)}
                      aria-pressed={choice?.address === address && choice.mode === "shield"}
                      onClick={() => choose("shield", address)}
                    >
                      Shield back
                    </button>
                    <CopyButton text={address}>Address</CopyButton>
                    <button type="button" className="quiet" onClick={() => setExported(address)}>
                      Export key
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        {choice && (
          <form onSubmit={submit} className="stack" noValidate>
            <div className="amount-field">
              <label htmlFor="amount">{choice.mode === "fund" ? "You move to" : "You shield from"} {shorten(choice.address)}, in XLM</label>
              <div className="amount-input">
                <input
                  id="amount"
                  inputMode="decimal"
                  autoComplete="off"
                  placeholder="0"
                  value={choice.amount}
                  onChange={({ target }) => {
                    setProblem(undefined);
                    setChoice({ ...choice, amount: target.value.replace(",", ".") });
                  }}
                />
              </div>
              <button type="button" className="text-button" disabled={most === 0n} onClick={() => setChoice({ ...choice, amount: plainUnits(most, nativeAsset) })}>
                {describe(most, nativeAsset.id)} {choice.mode === "fund" ? "sealed" : "can go back"}. Use all
              </button>
            </div>
            <p className="hint">
              {choice.mode === "fund"
                ? "The relayer fee is taken out of this amount. Stellar locks 1 XLM of it as the account's reserve."
                : "The reserve of about 1 XLM stays in the account. Money inside other apps must be taken out there first."}
            </p>
            {problem && <Problem>{problem}</Problem>}
            <button type="submit" className="primary">
              Review
            </button>
          </form>
        )}
        {!choice && problem && <Problem>{problem}</Problem>}
        <button type="button" className={accounts.length > 0 ? "secondary" : "primary"} onClick={() => void create()}>
          New disposable account
        </button>
      </section>
      <Envelope disclosure={disclose(toIntent(shown), snapshot.crowd[nativeAsset.id] ?? 0)} seed={snapshot.addressId} />
      {exported && (
        <SecretDialog
          title="Key of this account"
          warning="Anyone who has this key controls this account. It opens nothing else of your wallet. Import it into a Stellar wallet to use the account in any app."
          action="Show key"
          reveal={(passphrase) => session.worker.call("revealAccount", exported, passphrase)}
          onClose={() => setExported(undefined)}
        />
      )}
    </>
  );
}
