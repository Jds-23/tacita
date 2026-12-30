import { type ChangeEvent, useEffect, useState } from "react";
import { describe, plainUnits } from "../amount";
import { WALLET_FORMER_NAME, WALLET_NAME, WALLET_URL, WalletMissing, connectAccount } from "../chain/account";
import { type PriceQuote, quoteSwap } from "../chain/stellar";
import { assetById, assets } from "../config";
import { shorten } from "../disclosure";
import { RECONNECTING, RECONNECT_MILLISECONDS, isOutage, messageOf } from "../errors";
import { minimumOutput } from "../operation";
import type { Session } from "../session";
import { ExplorerLink, Problem } from "./common";
import { type Draft, TOLERANCES, draftUnits, otherAsset } from "./draft";
import { FlipIcon } from "./icons";
import { Tint } from "./Tint";

const QUOTE_DELAY_MILLISECONDS = 500;
const PERCENT_BASIS_POINTS = 100;
const HIGH_IMPACT = 0.05;

export interface FormProps {
  readonly draft: Draft;
  readonly available: bigint;
  readonly session: Session;
  readonly change: (changes: Partial<Draft>) => void;
}

function AssetSelect({ value, label, onChange }: { value: number; label: string; onChange: (asset: number) => void }) {
  return (
    <select aria-label={label} value={value} onChange={({ target }) => onChange(Number(target.value))}>
      {assets.map(({ id, code }) => (
        <option key={id} value={id}>
          {code}
        </option>
      ))}
    </select>
  );
}

function AmountField({ draft, available, change, label }: Omit<FormProps, "session"> & { label: string }) {
  const isSpend = draft.kind !== "deposit";
  const pickAsset = (asset: number): void => change({ asset, assetOut: draft.assetOut === asset ? otherAsset(asset) : draft.assetOut });
  return (
    <div className="amount-field">
      <label htmlFor="amount">{label}</label>
      <div className="amount-input">
        <input
          id="amount"
          inputMode="decimal"
          autoComplete="off"
          placeholder="0"
          value={draft.amount}
          onChange={({ target }) => change({ amount: target.value.replace(",", ".") })}
        />
        <AssetSelect value={draft.asset} label={`${label}: asset`} onChange={pickAsset} />
      </div>
      {isSpend && (
        <button
          type="button"
          className="text-button"
          disabled={available === 0n}
          onClick={() => change({ amount: plainUnits(available, assetById(draft.asset)) })}
        >
          {describe(available, draft.asset)} sealed. Use all
        </button>
      )}
    </div>
  );
}

export type QuoteState =
  | { readonly kind: "none" }
  | { readonly kind: "loading" }
  | { readonly kind: "reconnecting" }
  | { readonly kind: "ready"; readonly quote: PriceQuote }
  | { readonly kind: "failed"; readonly message: string };

export function useQuote(draft: Draft): QuoteState {
  const [state, setState] = useState<QuoteState>({ kind: "none" });
  const units = draftUnits(draft);
  useEffect(() => {
    if (units === 0n) {
      setState({ kind: "none" });
      return;
    }
    let isCurrent = true;
    setState({ kind: "loading" });
    const ask = (): void => {
      quoteSwap(draft.asset, draft.assetOut, units).then(
        (quote) => isCurrent && setState({ kind: "ready", quote }),
        (error: unknown) => {
          if (!isCurrent) return;
          if (!isOutage(error)) return setState({ kind: "failed", message: messageOf(error) });
          setState({ kind: "reconnecting" });
          timer = setTimeout(ask, RECONNECT_MILLISECONDS);
        },
      );
    };
    let timer = setTimeout(ask, QUOTE_DELAY_MILLISECONDS);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [units, draft.asset, draft.assetOut]);
  return state;
}

export function QuoteLines({ state, draft }: { state: QuoteState; draft: Draft }) {
  if (state.kind === "none") return <p className="quote-empty">Enter an amount to see the Soroswap price.</p>;
  if (state.kind === "loading") return <p className="quote-empty">Asking Soroswap for a price…</p>;
  if (state.kind === "reconnecting") return <p className="quote-empty">{RECONNECTING}. The price follows.</p>;
  if (state.kind === "failed") return <Problem>{state.message}</Problem>;
  const { output, priceImpact } = state.quote;
  return (
    <>
      <output className="quote-output">{describe(output, draft.assetOut)}</output>
      <dl className="quote-lines">
        <div>
          <dt>You get at least</dt>
          <dd>{describe(minimumOutput(output, draft.toleranceBasisPoints), draft.assetOut)}</dd>
        </div>
        <div className={priceImpact > HIGH_IMPACT ? "warn" : undefined}>
          <dt>Price impact</dt>
          <dd>{(priceImpact * PERCENT_BASIS_POINTS).toFixed(2)}%</dd>
        </div>
      </dl>
    </>
  );
}

export function SwapForm({ draft, available, change }: FormProps) {
  const quote = useQuote(draft);
  const flip = (): void => change({ asset: draft.assetOut, assetOut: draft.asset, amount: "" });
  return (
    <>
      <AmountField draft={draft} available={available} change={change} label="You sell" />
      <button type="button" className="flip" onClick={flip} aria-label="Swap the two assets">
        <FlipIcon />
      </button>
      <div className="quote" aria-live="polite">
        <span className="field-label">You buy {assetById(draft.assetOut).code}, before the relayer fee</span>
        <QuoteLines state={quote} draft={draft} />
      </div>
      <fieldset className="choices">
        <legend>Stop the trade if the price drops by more than</legend>
        {TOLERANCES.map((tolerance) => (
          <label key={tolerance}>
            <input
              type="radio"
              name="tolerance"
              checked={draft.toleranceBasisPoints === tolerance}
              onChange={() => change({ toleranceBasisPoints: tolerance })}
            />
            <span>{tolerance / PERCENT_BASIS_POINTS}%</span>
          </label>
        ))}
      </fieldset>
    </>
  );
}

export function SendForm({ draft, available, session, change }: FormProps) {
  const [problem, setProblem] = useState<string>();
  const setRecipient = async (text: string): Promise<void> => {
    const recipient = text.trim();
    change({ recipient, recipientId: "" });
    setProblem(undefined);
    if (!recipient) return;
    try {
      change({ recipientId: await session.worker.call("addressId", recipient) });
    } catch (error) {
      setProblem(`This address cannot be used here: ${messageOf(error)}.`);
    }
  };
  const readFile = async ({ target }: ChangeEvent<HTMLInputElement>): Promise<void> => {
    const [file] = target.files ?? [];
    if (file) await setRecipient(await file.text());
    target.value = "";
  };
  return (
    <>
      <AmountField draft={draft} available={available} change={change} label="You send" />
      <label>
        Recipient's private address
        <textarea
          className="mono address-input"
          rows={3}
          spellCheck={false}
          autoComplete="off"
          value={draft.recipient}
          onChange={({ target }) => void setRecipient(target.value)}
        />
      </label>
      <label className="file-button">
        Read it from a file
        <input type="file" accept="text/plain,.txt" onChange={(event) => void readFile(event)} />
      </label>
      {problem && <Problem>{problem}</Problem>}
      {draft.recipientId && (
        <div className="identity">
          <div className="swatch">
            <Tint seed={draft.recipientId} />
          </div>
          <p>
            Address ID <code>{draft.recipientId}</code>
            <span className="hint">Compare this ID with the recipient over another channel.</span>
          </p>
        </div>
      )}
      <label>
        Memo, only the recipient can read it
        <input value={draft.memo} autoComplete="off" onChange={({ target }) => change({ memo: target.value })} />
      </label>
    </>
  );
}

export function AccountPicker({ account, change }: { account: string; change: (changes: { account: string }) => void }) {
  const [problem, setProblem] = useState<unknown>();
  const [isBusy, setIsBusy] = useState(false);
  const connect = async (): Promise<void> => {
    setIsBusy(true);
    setProblem(undefined);
    try {
      change({ account: await connectAccount() });
    } catch (error) {
      setProblem(error);
    } finally {
      setIsBusy(false);
    }
  };
  return (
    <div className="account">
      <span className="field-label">From Stellar account</span>
      {account ? (
        <p className="account-row">
          <ExplorerLink kind="account" id={account}>
            <code>{shorten(account, 8)}</code>
          </ExplorerLink>
          <button type="button" className="text-button" onClick={() => void connect()}>
            Use another
          </button>
        </p>
      ) : (
        <button type="button" className="secondary" disabled={isBusy} onClick={() => void connect()}>
          {isBusy ? `Waiting for ${WALLET_NAME}…` : `Connect ${WALLET_NAME}`}
        </button>
      )}
      {problem !== undefined && (
        <Problem>
          {messageOf(problem)}{" "}
          {problem instanceof WalletMissing && (
            <a href={WALLET_URL} target="_blank" rel="noreferrer noopener">
              Get the extension
            </a>
          )}
        </Problem>
      )}
      {!account && (
        <p className="hint">
          Works with the {WALLET_NAME} extension, formerly {WALLET_FORMER_NAME}, set to Test Net.
        </p>
      )}
    </div>
  );
}

export function DepositForm({ draft, available, change }: FormProps) {
  return (
    <>
      <AmountField draft={draft} available={available} change={change} label="You deposit" />
      <AccountPicker account={draft.account} change={change} />
    </>
  );
}

export function WithdrawForm({ draft, available, change }: FormProps) {
  return (
    <>
      <AmountField draft={draft} available={available} change={change} label="You withdraw" />
      <label>
        To Stellar account
        <input
          className="mono"
          spellCheck={false}
          autoComplete="off"
          placeholder="G…"
          value={draft.payee}
          onChange={({ target }) => change({ payee: target.value })}
        />
      </label>
      <p className="hint">The relayer fee is taken out of this amount.</p>
    </>
  );
}
