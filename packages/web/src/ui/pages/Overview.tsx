import { formatUnits } from "../../amount";
import { assets, hasFaucet } from "../../config";
import type { Snapshot } from "../../wallet/protocol";
import { Faucet } from "../Faucet";
import { Record as Activity } from "../Record";
import { type PageProps, availableOf, isEmptyWallet, pendingOf } from "./page";

const BALANCE_DECIMALS = 4;

function Balances({ snapshot, isCurrent }: { snapshot: Snapshot; isCurrent: boolean }) {
  return (
    <section className="balances" aria-label="Sealed balance" data-current={isCurrent}>
      {assets.map((asset) => {
        const pending = pendingOf(snapshot, asset.id);
        return (
          <div key={asset.id} className="balance">
            <span className="field-label">Sealed {asset.code}</span>
            <strong data-balance={asset.code}>{formatUnits(availableOf(snapshot, asset.id), asset, BALANCE_DECIMALS)}</strong>
            {!isCurrent && <span className="hint">{snapshot.ledger > 0 ? `Not current, from ledger ${snapshot.ledger}` : "Not read from the pool yet"}</span>}
            {pending > 0n && <span className="hint">{formatUnits(pending, asset, BALANCE_DECIMALS)} waiting until ledger {snapshot.reservedUntil}</span>}
          </div>
        );
      })}
    </section>
  );
}

export function Overview({ snapshot, isCurrent, onReview }: PageProps) {
  return (
    <>
      {hasFaucet && isEmptyWallet(snapshot) && <Faucet isFirst request={snapshot.faucetRequest} onStart={onReview} />}
      <Balances snapshot={snapshot} isCurrent={isCurrent} />
      <Activity snapshot={snapshot} />
    </>
  );
}
