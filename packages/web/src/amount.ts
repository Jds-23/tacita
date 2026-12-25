import { type Asset, assetById } from "./config";

const MAXIMUM_UNITS = 2n ** 64n - 1n;
const DISPLAY_DECIMALS = 4;

export class AmountError extends Error {}

export function parseAmount(text: string, asset: Asset): bigint {
  const match = /^(\d+)(?:\.(\d*))?$/.exec(text.trim());
  if (!match) throw new AmountError("Enter a number, for example 12.5");
  const [, whole = "", fraction = ""] = match;
  if (fraction.length > asset.decimals) throw new AmountError(`${asset.code} has at most ${asset.decimals} decimals`);
  const units = BigInt(whole + fraction.padEnd(asset.decimals, "0"));
  if (units === 0n) throw new AmountError("Enter an amount above zero");
  if (units > MAXIMUM_UNITS) throw new AmountError("This amount is too large");
  return units;
}

export function formatUnits(units: bigint | string, asset: Asset, maximumDecimals = asset.decimals): string {
  const digits = BigInt(units).toString().padStart(asset.decimals + 1, "0");
  const whole = digits.slice(0, -asset.decimals);
  const fraction = digits.slice(-asset.decimals).slice(0, maximumDecimals).replace(/0+$/, "");
  const grouped = whole.replace(/\B(?=(\d{3})+$)/g, " ");
  return fraction ? `${grouped}.${fraction}` : grouped;
}

export const plainUnits = (units: bigint | string, asset: Asset): string => formatUnits(units, asset).replaceAll(" ", "");

export function describe(units: bigint | string, assetId: number, isExact = true): string {
  const asset = assetById(assetId);
  return `${formatUnits(units, asset, isExact ? asset.decimals : DISPLAY_DECIMALS)} ${asset.code}`;
}
