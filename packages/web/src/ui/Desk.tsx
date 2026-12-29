import { type FormEvent, type ReactNode, useState } from "react";
import { formatUnits } from "../amount";
import { assets, hasFaucet } from "../config";
import { disclose, shorten } from "../disclosure";
import type { Intent } from "../operation";
import type { Session } from "../session";
import type { Snapshot } from "../wallet/protocol";
import { CopyButton, Problem, saveFile } from "./common";
import { Accounts } from "./Accounts";
import { type Draft, type FormKind, draftProblem, emptyDraft, toIntent } from "./draft";
import { Envelope } from "./Envelope";
import { Faucet } from "./Faucet";
import { DepositForm, type FormProps, SendForm, SwapForm, WithdrawForm } from "./Forms";
import { Record } from "./Record";
import { Review } from "./Review";
import { Tint } from "./Tint";

const BALANCE_DECIMALS = 4;
const ID_LENGTH = 8;

const FORMS: Record<FormKind, { readonly label: string; readonly Form: (props: FormProps) => ReactNode }> = {
  swap: { label: "Swap", Form: SwapForm },
  transfer: { label: "Send", Form: SendForm },
  deposit: { label: "Deposit", Form: DepositForm },
  withdraw: { label: "Withdraw", Form: WithdrawForm },
};
const KINDS = Object.keys(FORMS) as FormKind[];

function Balances({ snapshot, isCurrent }: { snapshot: Snapshot; isCurrent: boolean }) {
  return (
    <section className="balances" aria-label="Sealed balance" data-current={isCurrent}>
      {assets.map((asset) => {
        const balance = snapshot.balances.find((entry) => entry.asset === asset.id);
        const pending = BigInt(balance?.pending ?? "0");
        return (
          <div key={asset.id} className="balance">
            <span className="field-label">Sealed {asset.code}</span>
            <strong data-balance={asset.code}>{formatUnits(balance?.available ?? "0", asset, BALANCE_DECIMALS)}</strong>
            {!isCurrent && <span className="hint">{snapshot.ledger > 0 ? `Not current, from ledger ${snapshot.ledger}` : "Not read from the pool yet"}</span>}
            {pending > 0n && <span className="hint">{formatUnits(pending, asset, BALANCE_DECIMALS)} waiting until ledger {snapshot.reservedUntil}</span>}
          </div>
        );
      })}
      <div className="own-address">
        <div className="swatch">
          <Tint seed={snapshot.addressId} />
        </div>
        <div>
          <span className="field-label">Your private address</span>
          <code title={snapshot.addressId}>ID {shorten(snapshot.addressId, ID_LENGTH)}</code>
          <div className="row">
            <CopyButton text={snapshot.address}>Copy</CopyButton>
            <button type="button" className="quiet" onClick={() => saveFile("private-address.txt", snapshot.address)}>
              Save as file
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}

export function Desk({ session, snapshot, isCurrent }: { session: Session; snapshot: Snapshot; isCurrent: boolean }) {
  const [draft, setDraft] = useState<Draft>(() => emptyDraft(snapshot.balances.length > 0 ? "swap" : "deposit"));
  const [isInAccounts, setIsInAccounts] = useState(false);
  const [problem, setProblem] = useState<string>();
  const [reviewed, setReviewed] = useState<Intent>();
  const change = (changes: Partial<Draft>): void => {
    setProblem(undefined);
    setDraft((previous) => ({ ...previous, ...changes }));
  };
  const available = BigInt(snapshot.balances.find(({ asset }) => asset === draft.asset)?.available ?? "0");
  const intent = toIntent(draft);
  const isEmpty = snapshot.balances.every(({ available: free, pending }) => BigInt(free) + BigInt(pending) === 0n);
  const hasFaucetFirst = hasFaucet && isEmpty;
  const { Form } = FORMS[draft.kind];
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    const found = draftProblem(draft, available, snapshot.addressId);
    setProblem(found);
    if (!found) setReviewed(intent);
  };
  const finish = (isDone: boolean): void => {
    setReviewed(undefined);
    if (isDone) change({ amount: "", memo: "", ...(reviewed?.kind === "faucet" ? { kind: "swap" } : {}) });
  };
  const tabs = (
    <nav className="tabs" aria-label="Kind of transaction">
      {KINDS.map((kind) => (
        <button
          key={kind}
          type="button"
          aria-current={!isInAccounts && draft.kind === kind ? "page" : undefined}
          onClick={() => {
            setIsInAccounts(false);
            change({ kind });
          }}
        >
          {FORMS[kind].label}
        </button>
      ))}
      <button type="button" aria-current={isInAccounts ? "page" : undefined} onClick={() => setIsInAccounts(true)}>
        Accounts
      </button>
    </nav>
  );
  return (
    <>
      <Balances snapshot={snapshot} isCurrent={isCurrent} />
      {hasFaucetFirst && <Faucet isFirst request={snapshot.faucetRequest} onStart={setReviewed} />}
      <div className="work">
        {isInAccounts ? (
          <Accounts session={session} snapshot={snapshot} tabs={tabs} onReview={setReviewed} />
        ) : (
          <>
            <section className="sheet" aria-label="New transaction">
              {tabs}
              {hasFaucet && !isEmpty && draft.kind === "deposit" && <Faucet request={snapshot.faucetRequest} onStart={setReviewed} />}
              <form onSubmit={submit} className="stack" noValidate>
                <Form key={draft.kind} draft={draft} available={available} session={session} change={change} />
                {problem && <Problem>{problem}</Problem>}
                <button type="submit" className={hasFaucetFirst ? "secondary" : "primary"}>
                  Review
                </button>
              </form>
            </section>
            <Envelope disclosure={disclose(intent, snapshot.crowd[draft.asset] ?? 0)} seed={snapshot.addressId} />
          </>
        )}
      </div>
      <Record snapshot={snapshot} />
      {reviewed && <Review session={session} snapshot={snapshot} intent={reviewed} onClose={finish} />}
    </>
  );
}
