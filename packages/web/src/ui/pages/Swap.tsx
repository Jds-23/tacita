import { useState } from "react";
import "../../styles/swap.css";
import { describe } from "../../amount";
import { assetById, assets } from "../../config";
import { disclose } from "../../disclosure";
import { RECONNECTING } from "../../errors";
import { type Intent, minimumOutput } from "../../operation";
import { Problem } from "../common";
import { TOLERANCES, otherAsset } from "../draft";
import { Envelope } from "../Envelope";
import { AmountCard, amountProblem, unitsOf } from "../flow/AmountCard";
import { AssetMark } from "../flow/Choices";
import { Flow, FlowBar, Summary, type SummaryRow } from "../flow/Flow";
import { FlipIcon, SettingsIcon } from "../icons";
import { type QuoteState, useQuote } from "../swap/useQuote";
import { type PageProps, availableOf } from "./page";

const PERCENT_BASIS_POINTS = 100;
const HIGH_IMPACT = 0.05;
const TOLERANCE_ID = "price-tolerance";

const percent = (basisPoints: number): string => `${basisPoints / PERCENT_BASIS_POINTS}%`;

const STATUS: Record<QuoteState["kind"], string> = {
  none: "Draft",
  loading: "Asking",
  reconnecting: "Reconnecting",
  ready: "Price ready",
  failed: "No price",
};

function missingPrice(state: QuoteState): string | undefined {
  switch (state.kind) {
    case "none":
    case "loading":
      return "Asking for a price…";
    case "reconnecting":
      return `${RECONNECTING}…`;
    case "failed":
      return "No price for this amount";
    case "ready":
      return undefined;
  }
}

function AssetSelect({ label, value, onChange }: { label: string; value: number; onChange: (asset: number) => void }) {
  return (
    <span className="token">
      <AssetMark asset={assetById(value)} />
      <select aria-label={label} value={value} onChange={({ target }) => onChange(Number(target.value))}>
        {assets.map(({ id, code }) => (
          <option key={id} value={id}>
            {code}
          </option>
        ))}
      </select>
    </span>
  );
}

function Output({ state, bought }: { state: QuoteState; bought: number }) {
  if (state.kind === "ready") return <output className="quote-output">{describe(state.quote.output, bought)}</output>;
  if (state.kind === "none") return <span className="hint">Enter an amount to see the price</span>;
  if (state.kind === "failed") return <span className="hint">No price</span>;
  return <span className="hint">{state.kind === "loading" ? "Asking Soroswap…" : `${RECONNECTING}. The price follows.`}</span>;
}

function priceRows(state: QuoteState, sold: number, bought: number, units: bigint, tolerance: number): SummaryRow[] {
  if (state.kind !== "ready" || units === 0n) return [];
  const { output, priceImpact } = state.quote;
  const rate = (output * 10n ** BigInt(assetById(sold).decimals)) / units;
  const impact = `${(priceImpact * PERCENT_BASIS_POINTS).toFixed(2)}%`;
  return [
    { label: "Price", value: `1 ${assetById(sold).code} = ${describe(rate, bought)}` },
    { label: "Price impact", value: priceImpact > HIGH_IMPACT ? <span className="swap-warning">{impact}, high</span> : impact },
    { label: "You get at least", value: `${describe(minimumOutput(output, tolerance), bought)}, before the relayer fee` },
  ];
}

export function Swap({ snapshot, onReview }: PageProps) {
  const [sold, setSold] = useState(() => assets.find(({ id }) => availableOf(snapshot, id) > 0n)?.id ?? assets[0]?.id ?? 0);
  const [bought, setBought] = useState(() => otherAsset(sold));
  const [amount, setAmount] = useState("");
  const [tolerance, setTolerance] = useState<number>(TOLERANCES[1]);
  const [isToleranceOpen, setIsToleranceOpen] = useState(false);
  const available = availableOf(snapshot, sold);
  const units = unitsOf(amount, sold);
  const { state, refresh } = useQuote(sold, bought, units);
  const intent: Intent = { kind: "swap", asset: sold, units, assetOut: bought, toleranceBasisPoints: tolerance };
  const missing = amountProblem(amount, sold, available, "More than your sealed balance") ?? missingPrice(state);
  const flip = (): void => {
    setSold(bought);
    setBought(sold);
    setAmount("");
  };
  const sell = (asset: number): void => {
    if (asset === bought) return flip();
    setSold(asset);
    setAmount("");
  };
  const buy = (asset: number): void => (asset === sold ? flip() : setBought(asset));
  return (
    <Flow
      label="Swap"
      onSubmit={() => !missing && onReview(intent)}
      bar={<FlowBar action="Review swap" missing={missing} fee="Set by the relayer, shown in the review" onCancel={amount ? () => setAmount("") : undefined} />}
      side={
        <>
          <Summary
            title="Price"
            status={STATUS[state.kind]}
            rows={[
              ...priceRows(state, sold, bought, units, tolerance),
              { label: "Price tolerance", value: percent(tolerance) },
              { label: "Goes to", value: "Your sealed balance" },
            ]}
            note="The review asks for a fresh price before you confirm."
          >
            {units > 0n && (
              <button type="button" className="text-button" disabled={state.kind === "loading"} onClick={refresh}>
                Ask for the price again
              </button>
            )}
          </Summary>
          <Envelope disclosure={disclose(intent, snapshot.crowd[sold] ?? 0)} seed={snapshot.addressId} />
        </>
      }
    >
      <div className="swap-cards">
        <AmountCard
          label="You sell"
          asset={sold}
          amount={amount}
          available={available}
          balanceLabel="sealed"
          assetControl={<AssetSelect label="You sell: asset" value={sold} onChange={sell} />}
          onAmount={setAmount}
        />
        <button type="button" className="flip" onClick={flip} aria-label="Swap the two assets">
          <FlipIcon />
        </button>
        <section className="amount-card" aria-label="You buy">
          <div className="swap-buy-head">
            <span className="field-label">You buy, before the relayer fee</span>
            <button
              type="button"
              className="icon-button"
              aria-label="Price tolerance"
              aria-expanded={isToleranceOpen}
              aria-controls={TOLERANCE_ID}
              onClick={() => setIsToleranceOpen(!isToleranceOpen)}
            >
              <SettingsIcon />
            </button>
          </div>
          <div className="amount-line">
            <AssetSelect label="You buy: asset" value={bought} onChange={buy} />
            <div className="swap-output" aria-live="polite">
              <Output state={state} bought={bought} />
            </div>
          </div>
          <fieldset id={TOLERANCE_ID} className="choices" hidden={!isToleranceOpen}>
            <legend>Stop the trade if the price drops by more than</legend>
            {TOLERANCES.map((choice) => (
              <label key={choice}>
                <input type="radio" name="tolerance" checked={tolerance === choice} onChange={() => setTolerance(choice)} />
                <span>{percent(choice)}</span>
              </label>
            ))}
          </fieldset>
        </section>
      </div>
      {state.kind === "failed" && <Problem>{state.message}</Problem>}
    </Flow>
  );
}
