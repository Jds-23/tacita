import { type ReactNode, useState } from "react";
import { describe } from "../amount";
import { shorten } from "../disclosure";
import type { HistoryEntry } from "../wasm/client_wasm.js";
import type { PublicEvent, Snapshot } from "../wallet/protocol";
import { ExplorerLink } from "./common";
import { EyeIcon, SealIcon } from "./icons";

const SHOWN_ENTRIES = 50;
const PREFIX_LENGTH = 12;

type View = "mine" | "public";

interface Line {
  readonly key: string;
  readonly title: string;
  readonly detail: ReactNode;
  readonly ledger: number;
  readonly transaction: string;
}

const withoutFee = (withdrawal: string, fee: string): bigint => BigInt(withdrawal) - BigInt(fee);

function ownText(entry: HistoryEntry): Pick<Line, "title" | "detail"> {
  switch (entry.kind) {
    case "deposited":
      return { title: `Deposited ${describe(entry.amount, entry.asset)}`, detail: "From your public account" };
    case "received":
      return { title: `Received ${describe(entry.amount, entry.asset)}`, detail: entry.memo ? `Memo: ${entry.memo}` : "No memo" };
    case "sent":
      return {
        title: `Sent ${describe(entry.amount, entry.asset)}`,
        detail: (
          <>
            To address ID <code>{entry.recipient_prefix.slice(0, PREFIX_LENGTH)}…</code>
          </>
        ),
      };
    case "consolidated":
      return { title: `Merged notes into ${describe(entry.amount, entry.asset)}`, detail: "Transfer to yourself" };
    case "withdrawn":
      return {
        title: `Withdrew ${describe(withoutFee(entry.withdrawal, entry.fee), entry.asset)}`,
        detail: `To ${shorten(entry.recipient)}, fee ${describe(entry.fee, entry.asset)}`,
      };
    case "swapped":
      return {
        title: `Swapped ${describe(withoutFee(entry.withdrawal, entry.fee), entry.asset_in)} for ${describe(entry.got, entry.asset_out)}`,
        detail: `Fee ${describe(entry.fee, entry.asset_in)}`,
      };
    case "unresolved":
      return { title: `Spent ${describe(entry.spent, entry.asset)}`, detail: "The outputs could not be read" };
  }
}

function publicText(event: PublicEvent): Pick<Line, "title" | "detail"> {
  switch (event.operation) {
    case "deposit":
      return { title: `An account deposited ${describe(event.amount, event.asset)}`, detail: "The account is named in the transaction" };
    case "transfer":
      return { title: "Someone sent something", detail: "Sender, recipient, asset and amount are not on chain" };
    case "withdraw":
      return {
        title: `Someone withdrew ${describe(withoutFee(event.withdrawal, event.fee), event.asset)}`,
        detail: `To ${shorten(event.recipient)}, origin not on chain`,
      };
    case "swap":
      return {
        title: `Someone swapped ${describe(withoutFee(event.withdrawal, event.fee), event.asset_in)} for ${describe(event.got, event.asset_out)}`,
        detail: "The trader is not on chain",
      };
  }
}

const ownLine = (entry: HistoryEntry): Line => ({ key: `${entry.first_leaf}/${entry.kind}`, ledger: entry.ledger, transaction: entry.transaction, ...ownText(entry) });
const publicLine = (event: PublicEvent): Line => ({ key: String(event.first_leaf), ledger: event.ledger, transaction: event.transaction, ...publicText(event) });

const VIEWS = [
  { view: "mine", label: "What you see", Icon: SealIcon },
  { view: "public", label: "What everyone sees", Icon: EyeIcon },
] as const;

export function Record({ snapshot }: { snapshot: Snapshot }) {
  const [view, setView] = useState<View>("mine");
  const all = view === "mine" ? snapshot.history.map(ownLine) : snapshot.events.map(publicLine);
  const lines = all.slice(-SHOWN_ENTRIES).reverse();
  return (
    <section className="record" data-view={view} aria-labelledby="record-title">
      <header>
        <h2 id="record-title">Record</h2>
        <fieldset className="choices">
          <legend className="visually-hidden">Whose view</legend>
          {VIEWS.map(({ view: option, label, Icon }) => (
            <label key={option}>
              <input type="radio" name="view" checked={view === option} onChange={() => setView(option)} />
              <span>
                <Icon /> {label}
              </span>
            </label>
          ))}
        </fieldset>
      </header>
      {view === "public" && <p className="hint">The whole pool, as an outsider reads it. Your own entries look like everyone else's.</p>}
      {lines.length === 0 ? (
        <p className="empty">{view === "mine" ? "Nothing yet. Your first deposit appears here." : "The pool has no entries yet."}</p>
      ) : (
        <ul>
          {lines.map(({ key, title, detail, ledger, transaction }) => (
            <li key={key}>
              <div>
                <strong>{title}</strong>
                <span>{detail}</span>
              </div>
              <div className="record-origin">
                <span>Ledger {ledger}</span>
                <ExplorerLink kind="tx" id={transaction} />
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
