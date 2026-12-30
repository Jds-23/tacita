import { describe, formatUnits } from "./amount";
import { assetById, hasFaucet, nativeAsset } from "./config";
import type { Intent, Plan } from "./operation";

export interface Fact {
  readonly label: string;
  readonly value: string;
}

export interface Disclosure {
  readonly headline: string;
  readonly visible: readonly Fact[];
  readonly hidden: readonly Fact[];
  readonly caution: string | undefined;
}

const SHORT_LENGTH = 6;
const LANDING = "The ledger it lands in";
const PENDING = "Set when you review";

export const PUBLIC_ACCOUNT_NOTICE = "This account is public. Everything done with it can be linked together.";

export const shorten = (text: string, length = SHORT_LENGTH): string => `${text.slice(0, length)}…${text.slice(-length)}`;

export const amountLabel = (units: bigint, asset: number): string => (units > 0n ? describe(units, asset) : `Amount of ${assetById(asset).code}`);

const crowdCaution = (crowd: number, asset: number): string => {
  const code = assetById(asset).code;
  const pool = crowd === 1 ? `Only 1 public ${code} deposit or swap output` : `At most ${crowd} public ${code} deposits and swap outputs`;
  return `${pool} can be the source of this money. An unusual amount or quick timing can still point to you.`;
};

function describeDeposit(intent: Extract<Intent, { kind: "deposit" }>, plan: Plan | undefined, isOwnPublic: boolean): Disclosure {
  return {
    headline: "A deposit is public. Privacy starts after it.",
    visible: [
      { label: isOwnPublic ? "Your public account" : "Your Stellar account", value: intent.account ? shorten(intent.account) : "The account you connect" },
      { label: "Asset and amount", value: amountLabel(intent.units, intent.asset) },
      { label: "Time", value: LANDING },
      ...(plan?.kind === "deposit" ? [{ label: "Highest network fee", value: `${formatUnits(plan.networkFee, assetById(1))} XLM` }] : []),
    ],
    hidden: [
      { label: "Your private address", value: "Never written on chain" },
      { label: "What you do with it next", value: "Later spends do not name this deposit" },
    ],
    caution: `Everyone can see that this account put money into the pool.${isOwnPublic ? ` ${PUBLIC_ACCOUNT_NOTICE}` : ""}`,
  };
}

function describeFaucet(intent: Extract<Intent, { kind: "faucet" }>, plan: Plan | undefined): Disclosure {
  return {
    headline: "The faucet's deposit is public. What you do next is not.",
    visible: [
      { label: "Paid by the faucet's account", value: shorten(intent.account) },
      { label: "Asset and amount", value: amountLabel(intent.units, intent.asset) },
      { label: "Time", value: LANDING },
      { label: "One-time code of your note (inner)", value: plan?.kind === "faucet" ? shorten(plan.inner) : "Set when you ask" },
    ],
    hidden: [
      { label: "Your private address", value: "Never written on chain" },
      { label: "What you do with it next", value: "Later spends do not name this deposit" },
    ],
    caution: "Everyone can see that the faucet paid someone. The faucet itself sees which deposit your browser asked for.",
  };
}

function describeTransfer(intent: Extract<Intent, { kind: "transfer" }>, plan: Plan | undefined): Disclosure {
  return {
    headline: "Outsiders see that someone sent something.",
    visible: [
      { label: "That a private transfer happened", value: "Not who made it" },
      { label: "Time", value: LANDING },
      { label: "Submitted by", value: plan?.kind === "spend" ? `Relayer ${shorten(plan.terms.relayer)}` : "The relayer's account" },
    ],
    hidden: [
      { label: "Sender", value: "You" },
      { label: "Recipient", value: intent.recipientId ? shorten(intent.recipientId) : "The address you enter" },
      { label: "Asset and amount", value: amountLabel(intent.units, intent.asset) },
      { label: "Memo", value: intent.memo || "None" },
    ],
    caution: undefined,
  };
}

function describeWithdrawal(intent: Extract<Intent, { kind: "withdraw" }>, plan: Plan | undefined, crowd: number, isOwnPublic: boolean): Disclosure {
  return {
    headline: "The money comes out in public. Its past stays sealed.",
    visible: [
      { label: isOwnPublic ? "Your public account" : "Recipient account", value: intent.recipient ? shorten(intent.recipient) : "The account you enter" },
      { label: "Asset and amount", value: amountLabel(intent.units, intent.asset) },
      { label: "Relayer fee", value: plan?.kind === "spend" ? describe(plan.terms.fee, intent.asset) : PENDING },
      { label: "Time", value: LANDING },
    ],
    hidden: [
      ...(isOwnPublic ? [] : [{ label: "Who withdrew", value: "You" }]),
      { label: "Where the money came from", value: "The note you spend is not named" },
      { label: "What you have left", value: "Your remaining balance" },
    ],
    caution: `${crowdCaution(crowd, intent.asset)} ${isOwnPublic ? PUBLIC_ACCOUNT_NOTICE : "Withdrawing to an account you deposited from links the two."}`,
  };
}

function describeFunding(intent: Extract<Intent, { kind: "fund" }>, plan: Plan | undefined, crowd: number): Disclosure {
  return {
    headline: "A public account that does not say it is yours.",
    visible: [
      { label: "Disposable account", value: intent.recipient ? shorten(intent.recipient) : "The account you choose" },
      { label: "Asset and amount", value: amountLabel(intent.units, intent.asset) },
      { label: "Relayer fee", value: plan?.kind === "spend" ? describe(plan.terms.fee, intent.asset) : PENDING },
      { label: "Time", value: LANDING },
      { label: "What the account does next", value: "Every balance, trade and payment" },
    ],
    hidden: [
      { label: "Who owns the account", value: "You" },
      { label: "Where the money came from", value: "The note you spend is not named" },
      { label: "What you have left", value: "Your remaining balance" },
    ],
    caution: `${crowdCaution(crowd, intent.asset)} Do not pay this account from another account of yours, that links the two.`,
  };
}

function describeShielding(intent: Extract<Intent, { kind: "shield" }>, plan: Plan | undefined): Disclosure {
  return {
    headline: "The money goes back under the seal.",
    visible: [
      { label: "Disposable account", value: intent.account ? shorten(intent.account) : "The account you choose" },
      { label: "Asset and amount", value: amountLabel(intent.units, intent.asset) },
      { label: "Time", value: LANDING },
      ...(plan?.kind === "deposit" ? [{ label: "Highest network fee", value: `${formatUnits(plan.networkFee, nativeAsset)} XLM` }] : []),
    ],
    hidden: [
      { label: "Your private address", value: "Never written on chain" },
      { label: "What you do with it next", value: "Later spends do not name this deposit" },
    ],
    caution: "Shielding the same amount you took out, or doing it soon after, makes the two easy to match.",
  };
}

function describeSwap(intent: Extract<Intent, { kind: "swap" }>, plan: Plan | undefined, crowd: number): Disclosure {
  const spend = plan?.kind === "spend" ? plan : undefined;
  return {
    headline: "Everyone sees the trade. Nobody sees the trader.",
    visible: [
      { label: "Sold", value: amountLabel(intent.units, intent.asset) },
      { label: "Bought", value: spend?.price ? `About ${describe(spend.price.output, intent.assetOut)}` : assetById(intent.assetOut).code },
      ...(spend?.minimumOut ? [{ label: "Your minimum", value: describe(spend.minimumOut, intent.assetOut) }] : []),
      { label: "Relayer fee", value: spend ? describe(spend.terms.fee, intent.asset) : PENDING },
      { label: "Time", value: LANDING },
    ],
    hidden: [
      { label: "Who traded", value: "You" },
      { label: "Who owns the output", value: "A new sealed note of yours" },
      { label: "Where the money came from", value: "The note you spend is not named" },
      { label: "What you have left", value: "Your remaining balance" },
    ],
    caution: crowdCaution(crowd, intent.asset),
  };
}

function describeMerge(plan: Extract<Plan, { kind: "spend" }>): Disclosure {
  return {
    headline: "Outsiders see one private transfer.",
    visible: [
      { label: "That a private transfer happened", value: "Not who made it" },
      { label: "Time", value: LANDING },
      { label: "Submitted by", value: `Relayer ${shorten(plan.terms.relayer)}` },
    ],
    hidden: [
      { label: "Sender and recipient", value: "Both are you" },
      { label: "Asset", value: assetById(plan.request.asset).code },
      { label: "Amount merged", value: "The total of your smaller notes" },
    ],
    caution: "Your next step will follow soon after this one. Waiting a while makes the two harder to connect.",
  };
}

export function disclose(intent: Intent, crowd: number, plan?: Plan, publicAddress?: string): Disclosure {
  if (plan?.kind === "spend" && plan.mergesLeft > 0) return describeMerge(plan);
  switch (intent.kind) {
    case "faucet":
      return describeFaucet(intent, plan);
    case "deposit":
      return describeDeposit(intent, plan, intent.account !== "" && intent.account === publicAddress);
    case "transfer":
      return describeTransfer(intent, plan);
    case "withdraw":
      return describeWithdrawal(intent, plan, crowd, intent.recipient !== "" && intent.recipient === publicAddress);
    case "fund":
      return describeFunding(intent, plan, crowd);
    case "shield":
      return describeShielding(intent, plan);
    case "swap":
      return describeSwap(intent, plan, crowd);
  }
}

export function settleDisclosure(disclosure: Disclosure, ledger: number, bought: string | undefined): Disclosure {
  const settled = ({ label, value }: Fact): Fact => {
    if (value === LANDING) return { label, value: `Ledger ${ledger}` };
    return label === "Bought" && bought ? { label, value: bought } : { label, value };
  };
  return { ...disclosure, visible: disclosure.visible.map(settled) };
}

export const SERVICE_NOTICE = `The ${hasFaucet ? "faucet, " : ""}relayer, indexer and Stellar RPC server also see your network address and when you connect. The RPC server sees the amounts you ask prices for and the accounts you look up, so it can link them.`;
