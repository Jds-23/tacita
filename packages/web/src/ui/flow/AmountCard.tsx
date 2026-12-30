import { type ReactNode, useId } from "react";
import { AmountError, describe, parseAmount, plainUnits } from "../../amount";
import { assetById } from "../../config";
import { AssetMark } from "./Choices";

const WHOLE = 100;
const SHARES = [25, 50, 75] as const;

export function unitsOf(amount: string, asset: number): bigint {
  try {
    return parseAmount(amount, assetById(asset));
  } catch (error) {
    if (error instanceof AmountError) return 0n;
    throw error;
  }
}

export function amountProblem(amount: string, asset: number, available: bigint | undefined, shortage: string): string | undefined {
  if (!amount) return "Enter an amount";
  try {
    const units = parseAmount(amount, assetById(asset));
    return available !== undefined && units > available ? shortage : undefined;
  } catch (error) {
    if (error instanceof AmountError) return error.message;
    throw error;
  }
}

interface AmountCardProps {
  readonly label: string;
  readonly asset: number;
  readonly amount: string;
  readonly available: bigint | undefined;
  readonly balanceLabel?: string;
  readonly assetControl?: ReactNode;
  readonly onAmount: (amount: string) => void;
}

export function AmountCard({ label, asset, amount, available, balanceLabel = "available", assetControl, onAmount }: AmountCardProps) {
  const field = useId();
  const token = assetById(asset);
  const most = available ?? 0n;
  const units = unitsOf(amount, asset);
  const share = most === 0n ? 0 : Number(units >= most ? WHOLE : (units * BigInt(WHOLE)) / most);
  const take = (percent: number): void => onAmount(percent === 0 ? "" : plainUnits((most * BigInt(percent)) / BigInt(WHOLE), token));
  return (
    <div className="amount-card">
      <label htmlFor={field}>{label}</label>
      <div className="amount-line">
        {assetControl ?? (
          <span className="token">
            <AssetMark asset={token} /> {token.code}
          </span>
        )}
        <input id={field} data-amount inputMode="decimal" autoComplete="off" placeholder="0" value={amount} onChange={({ target }) => onAmount(target.value.replace(",", "."))} />
      </div>
      <p className="hint">{available === undefined ? "Balance not read yet" : `${describe(available, asset)} ${balanceLabel}`}</p>
      <div className="shares" role="group" aria-label="Share of the balance">
        {SHARES.map((percent) => (
          <button key={percent} type="button" disabled={most === 0n} onClick={() => take(percent)}>
            {percent}%
          </button>
        ))}
        <button type="button" disabled={most === 0n} onClick={() => take(WHOLE)}>
          MAX
        </button>
      </div>
      <div className="share-line">
        <input type="range" min={0} max={WHOLE} value={share} disabled={most === 0n} aria-label={`${label}: percent of the balance`} onChange={({ target }) => take(Number(target.value))} />
        <output>{share}%</output>
      </div>
    </div>
  );
}
