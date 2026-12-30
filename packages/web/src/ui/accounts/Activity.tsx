import { describe } from "../../amount";
import type { HistoryEntry } from "../../wasm/client_wasm.js";
import { ExplorerLink } from "../common";

const SHOWN_FUNDINGS = 20;

type Withdrawal = Extract<HistoryEntry, { kind: "withdrawn" }>;

export function Activity({ history, address }: { history: readonly HistoryEntry[]; address: string }) {
  const fundings = history
    .filter((entry): entry is Withdrawal => entry.kind === "withdrawn" && entry.recipient === address)
    .slice(-SHOWN_FUNDINGS)
    .reverse();
  return (
    <section className="sheet account-block" aria-labelledby="account-activity-title">
      <h2 id="account-activity-title">Activity</h2>
      {fundings.length === 0 ? (
        <p className="hint">Your record shows no funding of this account from the pool.</p>
      ) : (
        <ul className="account-lines">
          {fundings.map((entry) => (
            <li key={entry.first_leaf}>
              <div>
                <strong>Funded {describe(BigInt(entry.withdrawal) - BigInt(entry.fee), entry.asset)}</strong>
                <span className="hint">From your sealed balance, fee {describe(entry.fee, entry.asset)}</span>
              </div>
              <div className="account-origin">
                <span className="hint">Ledger {entry.ledger}</span>
                <ExplorerLink kind="tx" id={entry.transaction} />
              </div>
            </li>
          ))}
        </ul>
      )}
      <p className="hint">Only funding from the pool is listed. Shield backs are not: your record does not say which account they came from.</p>
    </section>
  );
}
