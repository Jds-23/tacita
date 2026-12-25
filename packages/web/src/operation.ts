import type { Transaction } from "@stellar/stellar-sdk";
import { signWithAccount } from "./chain/account";
import { type QuoteRequest, fetchTerms, isExpiryUsable, submitSpend } from "./chain/relayer";
import { type PriceQuote, buildDeposit, publicBalance, quoteSwap, sendSigned, swapRoute, waitForTransaction } from "./chain/stellar";
import { assetById } from "./config";
import { NotLanded, OutcomeUnknown, Refused } from "./errors";
import type { Session } from "./session";
import type { Terms } from "./wasm/client_wasm.js";
import type { ProvingStage, SpendRequest } from "./wallet/protocol";

const ATTEMPTS = 3;
const DEPOSIT_EXPIRY_LEDGERS = 60;
const BASIS_POINTS = 10_000n;

export type Intent =
  | { readonly kind: "deposit"; readonly asset: number; readonly units: bigint; readonly account: string }
  | { readonly kind: "transfer"; readonly asset: number; readonly units: bigint; readonly recipient: string; readonly recipientId: string; readonly memo: string }
  | { readonly kind: "withdraw"; readonly asset: number; readonly units: bigint; readonly recipient: string }
  | { readonly kind: "swap"; readonly asset: number; readonly units: bigint; readonly assetOut: number; readonly toleranceBasisPoints: number };

export interface DepositPlan {
  readonly kind: "deposit";
  readonly intent: Extract<Intent, { kind: "deposit" }>;
  readonly transaction: Transaction;
  readonly networkFee: bigint;
  readonly counter: number;
  readonly expiryLedger: number;
}

export interface SpendPlan {
  readonly kind: "spend";
  readonly intent: Exclude<Intent, { kind: "deposit" }>;
  readonly request: SpendRequest;
  readonly terms: Terms;
  readonly price: PriceQuote | undefined;
  readonly minimumOut: bigint | undefined;
  readonly mergesLeft: number;
  readonly crowd: number;
}

export type Plan = DepositPlan | SpendPlan;
export type Step = ProvingStage | "sign" | "submit" | "confirm" | "sync";
export type Report = (step: Step, milliseconds?: number) => void;

export interface Receipt {
  readonly transaction: string;
  readonly ledger: number;
  readonly proofBytes: number | undefined;
  readonly provingMilliseconds: number | undefined;
}

export const stepsOf = (plan: Plan): readonly Step[] =>
  plan.kind === "deposit" ? ["sign", "submit", "confirm", "sync"] : ["build", "prove", "check", "submit", "confirm", "sync"];

const quoteRequest = (request: SpendRequest): QuoteRequest =>
  request.kind === "transfer" || request.kind === "merge"
    ? { operation: "transfer" }
    : { operation: request.kind, asset: request.asset };

export const minimumOutput = (output: bigint, toleranceBasisPoints: number): bigint =>
  (output * (BASIS_POINTS - BigInt(toleranceBasisPoints))) / BASIS_POINTS;

async function planDeposit(session: Session, intent: DepositPlan["intent"]): Promise<DepositPlan> {
  const { ledger } = await session.sync();
  const balance = await publicBalance(intent.account, assetById(intent.asset)).catch((error: unknown) => {
    if (error instanceof NotLanded) throw new Error(`This Stellar account cannot hold ${assetById(intent.asset).code} yet. It needs a trustline or funding first.`);
    throw error;
  });
  if (balance < intent.units) throw new Error("The connected Stellar account does not hold this amount.");
  const { counter, call } = await session.worker.call("prepareDeposit", intent.asset, intent.units.toString());
  const { transaction, networkFee } = await buildDeposit(intent.account, call);
  return { kind: "deposit", intent, transaction, networkFee, counter, expiryLedger: ledger + DEPOSIT_EXPIRY_LEDGERS };
}

async function checkRecipient(recipient: string, asset: number): Promise<void> {
  await publicBalance(recipient, assetById(asset)).catch((error: unknown) => {
    if (error instanceof NotLanded) {
      throw new Error(`The recipient cannot receive ${assetById(asset).code} yet. The account needs funding or a trustline first.`);
    }
    throw error;
  });
}

async function planSpend(session: Session, intent: SpendPlan["intent"]): Promise<SpendPlan> {
  const snapshot = await session.sync();
  const units = intent.units.toString();
  const funding = await session.worker.call("funding", intent.asset, units);
  if (funding.kind === "insufficient") throw new Error("Your sealed balance does not cover this amount.");
  const crowd = snapshot.crowd[intent.asset] ?? 0;
  if (funding.kind === "consolidate") {
    const terms = await fetchTerms({ operation: "transfer" }, snapshot.ledger);
    const request = { kind: "merge", asset: intent.asset, units } as const;
    return { kind: "spend", intent, request, terms, price: undefined, minimumOut: undefined, mergesLeft: funding.transfers, crowd };
  }
  const plan = { kind: "spend", intent, mergesLeft: 0, crowd } as const;
  if (intent.kind === "transfer") {
    const terms = await fetchTerms({ operation: "transfer" }, snapshot.ledger);
    const request = { kind: "transfer", asset: intent.asset, units, recipient: intent.recipient, memo: intent.memo } as const;
    return { ...plan, request, terms, price: undefined, minimumOut: undefined };
  }
  const terms = await fetchTerms({ operation: intent.kind, asset: intent.asset }, snapshot.ledger);
  const remaining = intent.units - BigInt(terms.fee);
  if (remaining <= 0n) throw new Error("The relayer fee is higher than this amount.");
  if (intent.kind === "withdraw") {
    await checkRecipient(intent.recipient, intent.asset);
    const request = { kind: "withdraw", asset: intent.asset, units, recipient: intent.recipient } as const;
    return { ...plan, request, terms, price: undefined, minimumOut: undefined };
  }
  const price = await quoteSwap(intent.asset, intent.assetOut, remaining);
  const minimumOut = minimumOutput(price.output, intent.toleranceBasisPoints);
  if (minimumOut <= 0n) throw new Error("This amount is too small to buy anything.");
  const request = {
    kind: "swap",
    asset: intent.asset,
    units,
    assetOut: intent.assetOut,
    minimumOut: minimumOut.toString(),
    route: swapRoute(intent.asset, intent.assetOut),
  } as const;
  return { ...plan, request, terms, price, minimumOut };
}

export const planOperation = (session: Session, intent: Intent): Promise<Plan> =>
  intent.kind === "deposit" ? planDeposit(session, intent) : planSpend(session, intent);

async function settle(session: Session, hash: string, expiryLedger: number, report: Report): Promise<number> {
  report("confirm");
  const ledger = await waitForTransaction(hash, expiryLedger);
  report("sync");
  await session.sync().catch(() => undefined);
  if (!isRecorded(session, hash)) await session.sync().catch(() => undefined);
  return ledger;
}

function isRecorded(session: Session, hash: string): boolean {
  const state = session.state();
  return state.phase === "open" && state.snapshot.history.some(({ transaction }) => transaction === hash);
}

async function runDeposit(session: Session, plan: DepositPlan, report: Report): Promise<Receipt> {
  report("sign");
  const signed = await signWithAccount(plan.transaction.toXDR(), plan.intent.account);
  report("submit");
  await session.worker.call("reserveDeposit", plan.counter, plan.expiryLedger);
  const transaction = await sendSigned(plan.transaction, signed, plan.expiryLedger);
  const ledger = await settle(session, transaction, plan.expiryLedger, report);
  return { transaction, ledger, proofBytes: undefined, provingMilliseconds: undefined };
}

const isDefinite = (error: unknown): boolean => error instanceof NotLanded || error instanceof Refused;

async function deliver(session: Session, plan: SpendPlan, report: Report): Promise<Receipt> {
  const { call, proofBytes, milliseconds } = await session.worker.prove((stage) => report(stage), plan.request, plan.terms);
  const { nullifiers, expiry_ledger: expiryLedger } = call.spend;
  report("submit", milliseconds.prove);
  session.adopt(await session.worker.call("reserve", nullifiers, expiryLedger));
  try {
    const transaction = await submitSpend(call).catch((error: unknown) => {
      throw isDefinite(error) ? error : new OutcomeUnknown(expiryLedger);
    });
    const ledger = await settle(session, transaction, expiryLedger, report);
    return { transaction, ledger, proofBytes, provingMilliseconds: milliseconds.prove };
  } catch (error) {
    if (isDefinite(error)) session.adopt(await session.worker.call("release", nullifiers));
    throw error;
  }
}

async function freshTerms(session: Session, plan: SpendPlan): Promise<Terms> {
  const { ledger } = await session.sync();
  if (isExpiryUsable(plan.terms.expiry_ledger, ledger)) return plan.terms;
  const terms = await fetchTerms(quoteRequest(plan.request), ledger);
  if (terms.relayer !== plan.terms.relayer || terms.fee !== plan.terms.fee) {
    throw new Error("The relayer changed its terms while you were reviewing. Review the new terms first.");
  }
  return terms;
}

async function runSpend(session: Session, plan: SpendPlan, report: Report): Promise<Receipt> {
  for (let attempt = 1; ; attempt += 1) {
    report("build");
    const terms = await freshTerms(session, plan);
    try {
      return await deliver(session, { ...plan, terms }, report);
    } catch (error) {
      const canRetry = error instanceof Refused && error.code === "duplicate_commitment" && attempt < ATTEMPTS;
      if (!canRetry) throw error;
    }
  }
}

export const runOperation = (session: Session, plan: Plan, report: Report): Promise<Receipt> =>
  plan.kind === "deposit" ? runDeposit(session, plan, report) : runSpend(session, plan, report);

