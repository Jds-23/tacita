import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import { formatUnits } from "../amount";
import { assets, hasFaucet } from "../config";
import { disclose } from "../disclosure";
import type { Intent } from "../operation";
import type { Session } from "../session";
import type { Snapshot } from "../wallet/protocol";
import { Accounts } from "./Accounts";
import { CopyButton, Problem, saveFile } from "./common";
import { type Draft, type FormKind, draftProblem, emptyDraft, toIntent } from "./draft";
import { Envelope } from "./Envelope";
import { Faucet } from "./Faucet";
import { DepositForm, type FormProps, SendForm, SwapForm, WithdrawForm } from "./Forms";
import { Record as Activity } from "./Record";
import { Review } from "./Review";
import type { Page } from "./route";
import { Settings } from "./Settings";
import { Tint } from "./Tint";

const BALANCE_DECIMALS = 4;

const FORMS: Record<FormKind, (props: FormProps) => ReactNode> = {
  swap: SwapForm,
  transfer: SendForm,
  deposit: DepositForm,
  withdraw: WithdrawForm,
};

const FORM_PAGES: Partial<Record<Page, FormKind>> = { send: "transfer", shield: "deposit", unshield: "withdraw", swap: "swap" };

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
    </section>
  );
}

function OwnAddress({ snapshot }: { snapshot: Snapshot }) {
  return (
    <section className="own-address sheet" aria-label="Your private address">
      <div className="identity">
        <div className="swatch">
          <Tint seed={snapshot.addressId} />
        </div>
        <p>
          Address ID <code>{snapshot.addressId}</code>
          <span className="hint">The person who pays you sees the same ID. Compare it over another channel.</span>
        </p>
      </div>
      <p>The address is long, so copy it or send it as a file.</p>
      <div className="row">
        <CopyButton text={snapshot.address}>Copy address</CopyButton>
        <button type="button" className="quiet" onClick={() => saveFile("private-address.txt", snapshot.address)}>
          Save as file
        </button>
      </div>
    </section>
  );
}

interface DeskProps {
  readonly session: Session;
  readonly snapshot: Snapshot;
  readonly page: Page;
  readonly isCurrent: boolean;
}

export function Desk({ session, snapshot, page, isCurrent }: DeskProps) {
  const [entered, setEntered] = useState<Draft>(() => emptyDraft("swap"));
  const [problem, setProblem] = useState<string>();
  const [reviewed, setReviewed] = useState<Intent>();
  useEffect(() => setProblem(undefined), [page]);
  const change = (changes: Partial<Draft>): void => {
    setProblem(undefined);
    setEntered((previous) => ({ ...previous, ...changes }));
  };
  const finish = (isDone: boolean): void => {
    setReviewed(undefined);
    if (isDone) change({ amount: "", memo: "" });
  };
  const isEmpty = snapshot.balances.every(({ available, pending }) => BigInt(available) + BigInt(pending) === 0n);

  const formPage = (kind: FormKind): ReactNode => {
    const draft: Draft = { ...entered, kind };
    const available = BigInt(snapshot.balances.find(({ asset }) => asset === draft.asset)?.available ?? "0");
    const intent = toIntent(draft);
    const Form = FORMS[kind];
    const submit = (event: FormEvent): void => {
      event.preventDefault();
      const found = draftProblem(draft, available, snapshot.addressId);
      setProblem(found);
      if (!found) setReviewed(intent);
    };
    return (
      <div className="work">
        <section className="sheet" aria-label="New transaction">
          {hasFaucet && kind === "deposit" && <Faucet request={snapshot.faucetRequest} onStart={setReviewed} />}
          <form onSubmit={submit} className="stack" noValidate>
            <Form key={kind} draft={draft} available={available} session={session} change={change} />
            {problem && <Problem>{problem}</Problem>}
            <button type="submit" className="primary">
              Review
            </button>
          </form>
        </section>
        <Envelope disclosure={disclose(intent, snapshot.crowd[draft.asset] ?? 0)} seed={snapshot.addressId} />
      </div>
    );
  };

  const content = (): ReactNode => {
    const kind = FORM_PAGES[page];
    if (kind) return formPage(kind);
    switch (page) {
      case "receive":
        return <OwnAddress snapshot={snapshot} />;
      case "accounts":
        return (
          <div className="work">
            <Accounts session={session} snapshot={snapshot} onReview={setReviewed} />
          </div>
        );
      case "activity":
        return <Activity snapshot={snapshot} />;
      case "settings":
        return <Settings session={session} />;
      default:
        return (
          <>
            {hasFaucet && isEmpty && <Faucet isFirst request={snapshot.faucetRequest} onStart={setReviewed} />}
            <Balances snapshot={snapshot} isCurrent={isCurrent} />
            <Activity snapshot={snapshot} />
          </>
        );
    }
  };

  return (
    <>
      {content()}
      {reviewed && <Review session={session} snapshot={snapshot} intent={reviewed} onClose={finish} />}
    </>
  );
}
