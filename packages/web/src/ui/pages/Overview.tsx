import { useState } from "react";
import { hasFaucet } from "../../config";
import "../../styles/overview.css";
import { useAccountStates } from "../accountStates";
import { Faucet } from "../Faucet";
import { EyeIcon, EyeOffIcon, RefreshIcon } from "../icons";
import { AccountsCard } from "../overview/AccountsCard";
import { shower } from "../overview/amounts";
import { AssetsTable } from "../overview/AssetsTable";
import { holdingsOf, pricedAsset, unitsOfAsset } from "../overview/holdings";
import { Portfolio } from "../overview/Portfolio";
import { PrivacySplit } from "../overview/PrivacySplit";
import { usePrice } from "../overview/usePrice";
import { usePublicBalances } from "../overview/usePublicBalances";
import { Record as Activity } from "../Record";
import { hrefOf } from "../route";
import { type PageProps, isEmptyWallet } from "./page";

const AMOUNTS_KEY = "amounts";
const HIDDEN = "hidden";
const SHOWN = "shown";
const ACTIVITY = "activity";

const TABS = [
  { detail: "", label: "Overview" },
  { detail: ACTIVITY, label: "Activity" },
] as const;

interface HoldingsProps extends PageProps {
  readonly isHidden: boolean;
  readonly round: number;
}

function Holdings({ snapshot, isCurrent, publicAccount, onPublicAccount, isHidden, round }: HoldingsProps) {
  const states = useAccountStates(snapshot.accounts, snapshot.ledger);
  const publicBalances = usePublicBalances(publicAccount, snapshot.ledger, round);
  const holdings = holdingsOf(snapshot, publicAccount, publicBalances, states);
  const priced = unitsOfAsset(holdings, pricedAsset);
  const quoted = usePrice(pricedAsset.id, typeof priced === "bigint" ? priced : 0n, round);
  const price = typeof priced === "bigint" ? quoted : ({ kind: "reading" } as const);
  const show = shower(isHidden);
  return (
    <>
      <Portfolio
        holdings={holdings}
        price={price}
        snapshot={snapshot}
        isCurrent={isCurrent}
        publicAccount={publicAccount}
        show={show}
        onPublicAccount={onPublicAccount}
      />
      <div className="overview-middle">
        <PrivacySplit holdings={holdings} price={price} show={show} />
        <AccountsCard accounts={snapshot.accounts} states={states} publicAccount={publicAccount} isHidden={isHidden} onPublicAccount={onPublicAccount} />
      </div>
      <AssetsTable holdings={holdings} price={price} show={show} isCurrent={isCurrent} ledger={snapshot.ledger} reservedUntil={snapshot.reservedUntil} />
      <p className="hint">Opening this page reads your accounts together, so the Stellar server can link them.</p>
    </>
  );
}

export function Overview(props: PageProps) {
  const { session, snapshot, detail, onReview } = props;
  const [isHidden, setIsHidden] = useState(() => localStorage.getItem(AMOUNTS_KEY) === HIDDEN);
  const [round, setRound] = useState(0);
  const [isRefreshing, setIsRefreshing] = useState(false);
  const isActivity = detail === ACTIVITY;
  const toggleAmounts = (): void => {
    localStorage.setItem(AMOUNTS_KEY, isHidden ? SHOWN : HIDDEN);
    setIsHidden(!isHidden);
  };
  const refresh = async (): Promise<void> => {
    setIsRefreshing(true);
    await session.sync().catch(() => undefined);
    setRound((previous) => previous + 1);
    setIsRefreshing(false);
  };
  return (
    <div className="overview">
      <div className="overview-bar">
        <nav className="overview-tabs" aria-label="Overview views">
          {TABS.map((tab) => (
            <a key={tab.label} href={hrefOf("overview", tab.detail)} aria-current={(tab.detail === ACTIVITY) === isActivity ? "page" : undefined}>
              {tab.label}
            </a>
          ))}
        </nav>
        {!isActivity && (
          <div className="overview-actions">
            <button type="button" className="icon-button" onClick={toggleAmounts} aria-pressed={isHidden} aria-label="Hide amounts" title={isHidden ? "Show amounts" : "Hide amounts"}>
              {isHidden ? <EyeOffIcon /> : <EyeIcon />}
            </button>
            <button type="button" className="icon-button" onClick={() => void refresh()} disabled={isRefreshing} aria-label="Refresh" title="Refresh">
              <RefreshIcon />
            </button>
          </div>
        )}
      </div>
      {isActivity ? (
        <Activity snapshot={snapshot} />
      ) : (
        <>
          {hasFaucet && isEmptyWallet(snapshot) && <Faucet isFirst request={snapshot.faucetRequest} onStart={onReview} />}
          <Holdings {...props} isHidden={isHidden} round={round} />
        </>
      )}
    </div>
  );
}
