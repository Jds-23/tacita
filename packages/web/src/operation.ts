import type { Transaction } from "@stellar/stellar-sdk";
import { signWithAccount } from "./chain/account";
import { type FaucetStatus, fetchFaucet, requestFunds } from "./chain/faucet";
import { type QuoteRequest, fetchTerms, isExpiryUsable, submitSpend } from "./chain/relayer";
import { type PriceQuote, Delivery, NEW_ACCOUNT_MINIMUM, accountState, buildDeposit, hasFailed, publicBalance, isUserAccount, quoteSwap, swapRoute } from "./chain/stellar";
import { pause } from "./chain/servers";
import { describe } from "./amount";
import { assetById, nativeAsset } from "./config";
import { NotLanded, type Refusal, Refused, Unreachable, isOutage, isUnavailable, messageOf } from "./errors";
import type { Session } from "./session";
import type { Terms } from "./wasm/client_wasm.js";
import type { FaucetRequest, Proved, ProvingStage, PublicEvent, Snapshot, SpendRequest } from "./wallet/protocol";

const WATCH_MILLISECONDS = 2_000;
const MAXIMUM_LOOKS = 5_000;
const DEPOSIT_EXPIRY_LEDGERS = 60;
const FAUCET_EXPIRY_LEDGERS = 720;
const ASK_ATTEMPTS = 5;
const EXPIRED = "The transaction expired before it reached the pool. Nothing was moved.";
const FAUCET_UNCONFIRMED = "The faucet has not confirmed the deposit. It may still arrive. Trying again asks for the same deposit, which is paid only once.";
const LOCKED = "The wallet was locked. It keeps watching once you open it again.";
const BASIS_POINTS = 10_000n;

export type Intent =
  | { readonly kind: "faucet"; readonly asset: number; readonly units: bigint; readonly account: string }
  | { readonly kind: "deposit"; readonly asset: number; readonly units: bigint; readonly account: string }
  | { readonly kind: "transfer"; readonly asset: number; readonly units: bigint; readonly recipient: string; readonly recipientId: string; readonly memo: string }
  | { readonly kind: "withdraw"; readonly asset: number; readonly units: bigint; readonly recipient: string }
  | { readonly kind: "fund"; readonly asset: number; readonly units: bigint; readonly recipient: string }
  | { readonly kind: "shield"; readonly asset: number; readonly units: bigint; readonly account: string }
  | { readonly kind: "swap"; readonly asset: number; readonly units: bigint; readonly assetOut: number; readonly toleranceBasisPoints: number };

export type DepositSigner = "varial" | "account" | "publicAccount";

export interface DepositPlan {
  readonly kind: "deposit";
  readonly signer: DepositSigner;
  readonly intent: Extract<Intent, { kind: "deposit" | "shield" }>;
  readonly transaction: Transaction;
  readonly networkFee: bigint;
  readonly counter: number;
  readonly inner: string;
  readonly expiryLedger: number;
}

export interface FaucetPlan {
  readonly kind: "faucet";
  readonly intent: Extract<Intent, { kind: "faucet" }>;
  readonly inner: string;
  readonly expiryLedger: number;
}

export interface SpendPlan {
  readonly kind: "spend";
  readonly intent: Exclude<Intent, { kind: "deposit" | "shield" | "faucet" }>;
  readonly request: SpendRequest;
  readonly terms: Terms;
  readonly price: PriceQuote | undefined;
  readonly minimumOut: bigint | undefined;
  readonly mergesLeft: number;
  readonly crowd: number;
}

export type Plan = DepositPlan | FaucetPlan | SpendPlan;
export type Step = ProvingStage | "ask" | "sign" | "signHere" | "submit" | "confirm";
export type Report = (step: Step) => void;

export interface Receipt {
  readonly transaction: string;
  readonly ledger: number;
  readonly proof: { readonly bytes: number; readonly milliseconds: number } | undefined;
}

const STEPS: Record<Plan["kind"], readonly Step[]> = {
  faucet: ["ask", "confirm"],
  deposit: ["sign", "submit", "confirm"],
  spend: ["build", "prove", "check", "submit", "confirm"],
};

const SIGN_HERE_STEPS: readonly Step[] = ["signHere", "submit", "confirm"];

export const stepsOf = (plan: Plan): readonly Step[] => (plan.kind === "deposit" && plan.signer !== "varial" ? SIGN_HERE_STEPS : STEPS[plan.kind]);

type FaucetIntent = FaucetPlan["intent"];
export const offeredIntent = ({ account, asset, amount }: FaucetStatus): FaucetIntent => ({ kind: "faucet", asset, units: BigInt(amount), account });
export const requestedIntent = ({ account, asset, units }: FaucetRequest): FaucetIntent => ({ kind: "faucet", asset, units: BigInt(units), account });

const quoteRequest = (request: SpendRequest): QuoteRequest =>
  request.kind === "transfer" || request.kind === "merge"
    ? { operation: "transfer" }
    : { operation: request.kind, asset: request.asset };

export const minimumOutput = (output: bigint, toleranceBasisPoints: number): bigint =>
  (output * (BASIS_POINTS - BigInt(toleranceBasisPoints))) / BASIS_POINTS;

async function checkRemainder({ account, asset, units }: DepositPlan["intent"], networkFee: bigint): Promise<void> {
  const state = await accountState(account);
  if (!state) throw new Error("This account does not exist on testnet yet. Fund it first.");
  const free = state.balance - state.reserve - networkFee;
  if (asset === nativeAsset.id && units > free) {
    throw new Error(`Stellar keeps a reserve in every account, and the network fee is paid from it too. You can shield at most ${describe(free > 0n ? free : 0n, asset)}.`);
  }
}

function signerOf({ kind, account }: DepositPlan["intent"], publicAddress: string): DepositSigner {
  if (kind === "deposit") return account === publicAddress ? "publicAccount" : "varial";
  if (account === publicAddress) throw new Error("This is your public account, not a disposable one. Shield from it as a public account.");
  return "account";
}

async function planDeposit(session: Session, intent: DepositPlan["intent"]): Promise<DepositPlan> {
  const { ledger, publicAddress } = await session.sync();
  const signer = signerOf(intent, publicAddress);
  const balance = await publicBalance(intent.account, assetById(intent.asset)).catch((error: unknown) => {
    if (error instanceof NotLanded) throw new Error(`This Stellar account cannot hold ${assetById(intent.asset).code} yet. It needs a trustline or funding first.`);
    throw error;
  });
  if (balance < intent.units) throw new Error(`${signer === "varial" ? "The connected Stellar account" : "This account"} does not hold this amount.`);
  const { counter, call } = await session.worker.call("prepareDeposit", intent.asset, intent.units.toString());
  const { transaction, networkFee } = await buildDeposit(intent.account, call);
  if (signer !== "varial") await checkRemainder(intent, networkFee);
  return { kind: "deposit", signer, intent, transaction, networkFee, counter, inner: call.inner, expiryLedger: ledger + DEPOSIT_EXPIRY_LEDGERS };
}

async function offeredFunds(): Promise<FaucetStatus> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await fetchFaucet();
    } catch (error) {
      if (!isUnavailable(error) || attempt === ASK_ATTEMPTS) throw error;
    }
    await pause(WATCH_MILLISECONDS);
  }
}

async function planFaucet(session: Session): Promise<FaucetPlan> {
  let snapshot = await session.sync();
  if (!snapshot.faucetRequest) {
    const { account, asset, amount } = await offeredFunds();
    snapshot = await session.worker.call("requestFaucet", account, asset, amount, snapshot.ledger + FAUCET_EXPIRY_LEDGERS);
    session.adopt(snapshot);
  }
  const { ledger, faucetRequest } = snapshot;
  if (!faucetRequest) throw new Error("The deposit has already arrived. Check your record.");
  return { kind: "faucet", intent: requestedIntent(faucetRequest), inner: faucetRequest.inner, expiryLedger: ledger + DEPOSIT_EXPIRY_LEDGERS };
}

async function checkRecipient(recipient: string, asset: number, received: bigint): Promise<void> {
  await publicBalance(recipient, assetById(asset)).catch(async (error: unknown) => {
    if (error instanceof NotLanded) {
      if (asset === nativeAsset.id && isUserAccount(recipient) && !(await accountState(recipient))) {
        if (received >= NEW_ACCOUNT_MINIMUM) return;
        throw new Error(`This account does not exist yet. It needs at least ${describe(NEW_ACCOUNT_MINIMUM, asset)} after the relayer fee to be created.`);
      }
      throw new Error(`The recipient cannot receive ${assetById(asset).code} yet. The account needs funding or a trustline first.`);
    }
    throw error;
  });
}

async function planSpend(session: Session, intent: SpendPlan["intent"]): Promise<SpendPlan> {
  const snapshot = await session.sync();
  if (intent.kind === "fund" && intent.recipient === snapshot.publicAddress) {
    throw new Error("This is your public account, not a disposable one. Unshield to it instead.");
  }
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
  const terms = await fetchTerms({ operation: intent.kind === "swap" ? "swap" : "withdraw", asset: intent.asset }, snapshot.ledger);
  const remaining = intent.units - BigInt(terms.fee);
  if (remaining <= 0n) throw new Error("The relayer fee is higher than this amount.");
  if (intent.kind === "withdraw" || intent.kind === "fund") {
    await checkRecipient(intent.recipient, intent.asset, remaining);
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

export function planOperation(session: Session, intent: Intent): Promise<Plan> {
  if (intent.kind === "faucet") return planFaucet(session);
  return intent.kind === "deposit" || intent.kind === "shield" ? planDeposit(session, intent) : planSpend(session, intent);
}

type Landed = (event: PublicEvent) => boolean;

function findEvent(snapshot: Snapshot, hasLanded: Landed): PublicEvent | undefined {
  return snapshot.events.findLast(hasLanded);
}

async function watch(session: Session, hasLanded: Landed, expiryLedger: number, onIdle?: () => Promise<void>, expired = EXPIRED): Promise<PublicEvent> {
  for (let look = 0; look < MAXIMUM_LOOKS; look += 1) {
    const snapshot = await session.sync().catch(() => undefined);
    const event = snapshot && findEvent(snapshot, hasLanded);
    if (event) return event;
    if (snapshot && snapshot.ledger > expiryLedger) {
      throw new NotLanded(expired);
    }
    if (session.state().phase !== "open") throw new Error(LOCKED);
    await onIdle?.();
    await pause(WATCH_MILLISECONDS);
  }
  throw new Error("The pool could not be read for a long time. Your record shows the transaction once the connection is back.");
}

const FAUCET_REFUSALS: Partial<Record<Refusal, string>> = {
  rate_limited: "The faucet has reached its limit for now. Try again later.",
  simulation_failed: "The pool does not accept the faucet's deposit right now. Nothing was paid.",
};

const mayStillPay = (error: unknown): boolean => error instanceof Unreachable || isUnavailable(error);

async function askFaucet(session: Session, { intent, inner }: FaucetPlan): Promise<string | undefined> {
  let attempts = 0;
  for (let look = 0; look < MAXIMUM_LOOKS; look += 1) {
    try {
      return await requestFunds(intent.asset, inner);
    } catch (error) {
      if (error instanceof Refused && error.code === "duplicate_commitment") return undefined;
      const refusal = error instanceof Refused ? FAUCET_REFUSALS[error.code] : undefined;
      if (refusal) throw new NotLanded(refusal);
      if (!mayStillPay(error)) throw error;
    }
    const isReconnecting = await session.sync().then(() => false, isOutage);
    if (session.state().phase !== "open") throw new Error(LOCKED);
    if (!isReconnecting) attempts += 1;
    if (attempts === ASK_ATTEMPTS) break;
    await pause(WATCH_MILLISECONDS);
  }
  throw new NotLanded(FAUCET_UNCONFIRMED);
}

async function runFaucet(session: Session, plan: FaucetPlan, report: Report): Promise<Receipt> {
  report("ask");
  let hash = await askFaucet(session, plan);
  report("confirm");
  const event = await watch(
    session,
    (entry) => entry.operation === "deposit" && entry.inner === plan.inner,
    plan.expiryLedger,
    async () => {
      if (hash && (await hasFailed(hash))) hash = await askFaucet(session, plan);
    },
    FAUCET_UNCONFIRMED,
  );
  return { transaction: event.transaction, ledger: event.ledger, proof: undefined };
}

function signDeposit(session: Session, { signer, intent, transaction }: DepositPlan): Promise<string> {
  const envelope = transaction.toXDR();
  switch (signer) {
    case "varial":
      return signWithAccount(envelope, intent.account);
    case "account":
      return session.worker.call("signAsAccount", intent.account, envelope);
    case "publicAccount":
      return session.worker.call("signPublicDeposit", envelope);
  }
}

async function runDeposit(session: Session, plan: DepositPlan, report: Report): Promise<Receipt> {
  report(plan.signer === "varial" ? "sign" : "signHere");
  const signed = await signDeposit(session, plan);
  report("submit");
  await session.worker.call("reserveDeposit", plan.counter, plan.expiryLedger);
  const delivery = new Delivery(plan.transaction, signed);
  await delivery.send();
  report("confirm");
  const event = await watch(
    session,
    (entry) => entry.operation === "deposit" && entry.inner === plan.inner,
    plan.expiryLedger,
    async () => {
      await delivery.checkFailure();
      await delivery.send();
    },
  );
  return { transaction: event.transaction, ledger: event.ledger, proof: undefined };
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

export class Waiting extends Error {
  constructor(
    readonly proved: Proved,
    cause: unknown,
  ) {
    super(messageOf(cause), { cause });
  }

  get expiryLedger(): number {
    return this.proved.call.spend.expiry_ledger;
  }
}

export async function watchSpend(session: Session, { call, proofBytes, milliseconds }: Proved): Promise<Receipt> {
  const { nullifiers, commitments, expiry_ledger: expiryLedger } = call.spend;
  const spendsOurs = (event: PublicEvent): boolean =>
    event.operation !== "deposit" && event.nullifiers.some((nullifier) => nullifiers.includes(nullifier));
  const holdsOurs = (event: PublicEvent): boolean =>
    event.operation !== "deposit" && commitments.every((commitment, position) => event.commitments[position] === commitment);
  const event = await watch(session, (entry) => holdsOurs(entry) || spendsOurs(entry), expiryLedger);
  if (!holdsOurs(event)) throw new NotLanded("These notes were spent by another transaction. Check your record before you try again.");
  if (!spendsOurs(event)) {
    throw new Error("The pool holds the outputs of this transaction, but the event source reports other notes as spent. It was executed, do not make it again.");
  }
  return { transaction: event.transaction, ledger: event.ledger, proof: { bytes: proofBytes, milliseconds: milliseconds.prove } };
}

export async function deliver(session: Session, proved: Proved, report: Report): Promise<Receipt> {
  report("submit");
  try {
    await submitSpend(proved.call);
  } catch (error) {
    throw new Waiting(proved, error);
  }
  report("confirm");
  return watchSpend(session, proved);
}

async function runSpend(session: Session, plan: SpendPlan, report: Report): Promise<Receipt> {
  report("build");
  const terms = await freshTerms(session, plan);
  const proved = await session.worker.prove(report, plan.request, terms);
  const { nullifiers, expiry_ledger: expiryLedger } = proved.call.spend;
  session.adopt(await session.worker.call("reserve", nullifiers, expiryLedger));
  return deliver(session, proved, report);
}

export function runOperation(session: Session, plan: Plan, report: Report): Promise<Receipt> {
  if (plan.kind === "faucet") return runFaucet(session, plan, report);
  return plan.kind === "deposit" ? runDeposit(session, plan, report) : runSpend(session, plan, report);
}

