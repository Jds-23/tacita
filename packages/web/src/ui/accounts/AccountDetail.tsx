import { type FormEvent, useEffect, useRef, useState } from "react";
import { describe } from "../../amount";
import { assets, nativeAsset } from "../../config";
import { disclose } from "../../disclosure";
import type { Intent } from "../../operation";
import type { Session } from "../../session";
import type { DisposableAccount, Snapshot } from "../../wallet/protocol";
import { type Holding, type Known, balanceText, isPresent, useAccountStates, useHolding } from "../accountStates";
import { CopyButton, ExplorerLink, Problem } from "../common";
import { Envelope } from "../Envelope";
import { AssetMark } from "../flow/Choices";
import { AmountCard } from "../flow/AmountCard";
import { BackIcon } from "../icons";
import { availableOf } from "../pages/page";
import { hrefOf } from "../route";
import { SecretDialog } from "../SecretDialog";
import { Activity } from "./Activity";
import { type Mode, problemOf, spendable, toIntent } from "./funding";
import { accountName, statusText } from "./names";

function holdingText(holding: Holding, asset: number): string {
  if (holding === undefined) return "Reading…";
  if (holding === "failed") return "Could not be read";
  return holding === "none" ? "None, no trustline" : describe(holding, asset, false);
}

function TokenRow({ address, asset, ledger, state }: { address: string; asset: (typeof assets)[number]; ledger: number; state: Known }) {
  const isNative = asset.id === nativeAsset.id;
  const holding = useHolding(address, asset.id, ledger, !isNative && isPresent(state));
  return (
    <li>
      <span className="account-token">
        <AssetMark asset={asset} />
        <strong>{asset.code}</strong>
      </span>
      <strong>{isNative || !isPresent(state) ? balanceText(state) : holdingText(holding, asset.id)}</strong>
    </li>
  );
}

function Strip({ state }: { state: Known }) {
  const unknown = balanceText(state);
  const cell = (units: bigint | undefined): string => (units === undefined ? unknown : describe(units, nativeAsset.id, false));
  return (
    <section className="account-grid account-strip" aria-label="Balance of this account">
      <div>
        <span className="field-label">Balance</span>
        <strong className="account-balance">{unknown}</strong>
      </div>
      <div>
        <span className="field-label">Can be shielded back</span>
        <strong>{cell(isPresent(state) ? spendable(state) : undefined)}</strong>
      </div>
      <div>
        <span className="field-label">Kept as reserve by Stellar</span>
        <strong>{cell(isPresent(state) ? state.reserve : undefined)}</strong>
      </div>
    </section>
  );
}

interface AccountDetailProps {
  readonly account: DisposableAccount;
  readonly session: Session;
  readonly snapshot: Snapshot;
  readonly onReview: (intent: Intent) => void;
}

export function AccountDetail({ account, session, snapshot, onReview }: AccountDetailProps) {
  const { address } = account;
  const state = useAccountStates([account], snapshot.ledger)[address];
  const [chosen, setChosen] = useState<Mode>();
  const [amount, setAmount] = useState("");
  const [problem, setProblem] = useState<string>();
  const [isExporting, setIsExporting] = useState(false);
  const mode = chosen ?? (state === "missing" ? "fund" : undefined);
  const sealed = availableOf(snapshot, nativeAsset.id);
  const choice = { mode: mode ?? "fund", address, amount };
  const form = useRef<HTMLFormElement>(null);
  const [asked, setAsked] = useState(0);
  useEffect(() => {
    if (asked > 0) form.current?.querySelector<HTMLInputElement>("[data-amount]")?.focus();
  }, [asked]);
  const choose = (next: Mode): void => {
    setProblem(undefined);
    setAmount("");
    setChosen(next);
    setAsked((count) => count + 1);
  };
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    if (!mode) return;
    const found = problemOf(choice, sealed, state);
    setProblem(found);
    if (!found) onReview(toIntent(choice));
  };
  return (
    <div className="accounts-page">
      <header className="account-head">
        <a className="button quiet account-back" href={hrefOf("accounts")} aria-label="Back to accounts">
          <BackIcon />
        </a>
        <h2>{accountName(account)}</h2>
        <span className="pill">{statusText(state)}</span>
      </header>
      <Strip state={state} />
      <div className="account-columns">
        <div className="account-main">
          {mode && (
            <>
              <form ref={form} onSubmit={submit} className="account-action" aria-label={mode === "fund" ? "Fund this account" : "Shield back"} noValidate>
                <AmountCard
                  label={mode === "fund" ? "You move to this account" : "You shield from this account"}
                  asset={nativeAsset.id}
                  amount={amount}
                  available={mode === "fund" ? sealed : isPresent(state) ? spendable(state) : undefined}
                  balanceLabel={mode === "fund" ? "sealed" : "can go back"}
                  onAmount={(next) => {
                    setProblem(undefined);
                    setChosen(mode);
                    setAmount(next);
                  }}
                />
                <p className="hint">
                  {mode === "fund"
                    ? "The relayer fee is taken out of this amount. Stellar locks 1 XLM of it as the account's reserve."
                    : "The reserve of about 1 XLM stays in the account. Money inside other apps must be taken out there first."}
                </p>
                {problem && <Problem>{problem}</Problem>}
                <button type="submit" className="primary">
                  Review
                </button>
              </form>
              <Envelope disclosure={disclose(toIntent(choice), snapshot.crowd[nativeAsset.id] ?? 0)} seed={snapshot.addressId} />
            </>
          )}
          <section className="sheet account-block" aria-labelledby="account-tokens-title">
            <h2 id="account-tokens-title">Tokens</h2>
            <ul className="account-lines">
              {assets.map((asset) => (
                <TokenRow key={asset.id} address={address} asset={asset} ledger={snapshot.ledger} state={state} />
              ))}
            </ul>
          </section>
          <Activity history={snapshot.history} address={address} />
        </div>
        <section className="sheet account-block account-details" aria-labelledby="account-details-title">
          <h2 id="account-details-title">Account details</h2>
          <dl>
            <div>
              <dt>Network</dt>
              <dd>Stellar testnet</dd>
            </div>
            <div>
              <dt>Type</dt>
              <dd>Disposable account, public on chain</dd>
            </div>
            <div>
              <dt>Address</dt>
              <dd>
                <code>{address}</code>
              </dd>
            </div>
          </dl>
          <div className="row">
            <CopyButton text={address}>Copy address</CopyButton>
            <ExplorerLink kind="account" id={address}>
              Explorer
            </ExplorerLink>
          </div>
          <button type="button" className="primary" aria-pressed={mode === "fund"} onClick={() => choose("fund")}>
            Fund
          </button>
          <button type="button" className="secondary" aria-pressed={mode === "shield"} disabled={!isPresent(state)} onClick={() => choose("shield")}>
            Shield back
          </button>
          <button type="button" className="text-button" onClick={() => setIsExporting(true)}>
            Export key
          </button>
        </section>
      </div>
      {isExporting && (
        <SecretDialog
          title="Key of this account"
          warning="Anyone who has this key controls this account. It opens nothing else of your wallet. Import it into a Stellar wallet to use the account in any app."
          action="Show key"
          reveal={(passphrase) => session.worker.call("revealAccount", address, passphrase)}
          onClose={() => setIsExporting(false)}
        />
      )}
    </div>
  );
}
