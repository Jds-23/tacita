import { randomBytes } from "node:crypto";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { Address, Keypair } from "@stellar/stellar-sdk";
import deployment from "../../../deployments/testnet.json";
import { fixtureAccount } from "../src/fixture/account";
import type { PoolEvent, SpendCall } from "../src/wasm/client_wasm.js";

interface FixtureLedger {
  readonly root: string;
  readonly nextIndex: number;
  commitment(inner: string, amount: bigint, asset: number): string;
  append(commitments: string[]): void;
  verify(call: SpendCall): void;
}

interface FixtureModule {
  FixtureLedger: { new (network: string, pool: string, verifier: string): FixtureLedger; isDigest(text: string): boolean };
}

const require = createRequire(import.meta.url);
const wasm = require(fileURLToPath(new URL("../../../target/web-fixture/web_fixture.js", import.meta.url))) as FixtureModule;

export const FIRST_LEDGER = deployment.deployed_ledger;
export const LEDGER_MILLISECONDS = 1_500;
export const RELAYER_FEE = 20_000n;
export const EXPIRY_LEDGERS = 120;
const UNIT = 10_000_000n;
const NATIVE_ASSET = 1;
export const FAUCET_ASSET = 1;
export const FAUCET_AMOUNT = 100n * UNIT;
const NEW_ACCOUNT_MINIMUM = UNIT;
const FUNDED = 10_000n * UNIT;
const FEE_NUMERATOR = 997n;
const FEE_DENOMINATOR = 1_000n;
const ROOT_HISTORY = 256;
const ENVELOPE_BYTES = 1_217;
const SEEDED_LEDGER_GAP = 7;

export type Refusal =
  | "malformed_request"
  | "unsupported_asset"
  | "fee_too_low"
  | "expired"
  | "unknown_root"
  | "nullifier_spent"
  | "duplicate_commitment"
  | "simulation_failed"
  | "rate_limited"
  | "out_of_range";

export class Refused extends Error {
  constructor(readonly code: Refusal) {
    super(code);
  }
}

type EventBody = PoolEvent extends infer Event ? (Event extends PoolEvent ? Omit<Event, "first_leaf" | "ledger" | "transaction"> : never) : never;

interface Settled {
  readonly ledger: number;
  readonly isSuccess: boolean;
}

function requireThat(condition: boolean, code: Refusal): asserts condition {
  if (!condition) throw new Refused(code);
}

export class World {
  readonly relayer = Keypair.random().publicKey();
  readonly faucet = Keypair.random().publicKey();
  readonly #funded = new Set([fixtureAccount.publicKey(), this.faucet, deployment.admin]);
  readonly #given = new Map<string, string>();
  readonly events: PoolEvent[] = [];
  readonly #ledger = new wasm.FixtureLedger(deployment.network_id, deployment.pool, deployment.verifier);
  readonly #roots: string[] = [];
  readonly #nullifiers = new Set<string>();
  readonly #commitments = new Set<string>();
  readonly #settled = new Map<string, Settled>();
  readonly #balances = new Map<string, bigint>();
  readonly #reserves = new Map([
    [1, 5_000n * UNIT],
    [2, 2_000n * UNIT],
  ]);
  #sequence = FIRST_LEDGER;

  constructor() {
    this.#roots.push(this.#ledger.root);
    this.#seed();
    setInterval(() => (this.#sequence += 1), LEDGER_MILLISECONDS);
  }

  get ledger(): number {
    return this.#sequence;
  }

  get root(): string {
    return this.#ledger.root;
  }

  get nextIndex(): number {
    return this.#ledger.nextIndex;
  }

  asset(contract: string): number {
    return deployment.assets.find((asset) => asset.contract === contract)?.id ?? 0;
  }

  balance(account: string, asset: number): bigint {
    return this.#balances.get(`${account}/${asset}`) ?? (this.#funded.has(account) ? FUNDED : 0n);
  }

  exists(account: string): boolean {
    return this.#funded.has(account) || this.#balances.has(`${account}/${NATIVE_ASSET}`);
  }

  pay(account: string, amount: bigint): void {
    this.#balances.set(`${account}/${NATIVE_ASSET}`, this.balance(account, NATIVE_ASSET) - amount);
  }

  amountOut(assetIn: number, assetOut: number, amount: bigint): bigint {
    const [reserveIn, reserveOut] = [this.#reserves.get(assetIn), this.#reserves.get(assetOut)];
    requireThat(reserveIn !== undefined && reserveOut !== undefined && assetIn !== assetOut, "unsupported_asset");
    const paid = amount * FEE_NUMERATOR;
    return (paid * reserveOut) / (reserveIn * FEE_DENOMINATOR + paid);
  }

  settled(transaction: string): Settled | undefined {
    const settled = this.#settled.get(transaction);
    return settled && settled.ledger <= this.#sequence ? settled : undefined;
  }

  deposit(from: string, asset: number, amount: bigint, inner: string, transaction: string): void {
    requireThat(amount > 0n && this.balance(from, asset) >= amount, "simulation_failed");
    this.#balances.set(`${from}/${asset}`, this.balance(from, asset) - amount);
    this.#deposit(asset, amount, inner, transaction);
    this.#settle(transaction);
  }

  give(asset: number, inner: string): string {
    requireThat(asset === FAUCET_ASSET, "unsupported_asset");
    requireThat(wasm.FixtureLedger.isDigest(inner), "malformed_request");
    const known = this.#given.get(inner);
    if (known) return known;
    const transaction = randomBytes(32).toString("hex");
    this.deposit(this.faucet, asset, FAUCET_AMOUNT, inner, transaction);
    this.#given.set(inner, transaction);
    return transaction;
  }

  submit(call: SpendCall): string {
    const { spend } = call;
    requireThat(spend.relayer === this.relayer, "malformed_request");
    requireThat(spend.expiry_ledger >= this.#sequence, "expired");
    requireThat(this.#roots.includes(spend.root), "unknown_root");
    requireThat(!spend.nullifiers.some((nullifier) => this.#nullifiers.has(nullifier)), "nullifier_spent");
    requireThat(!spend.commitments.some((commitment) => this.#commitments.has(commitment)), "duplicate_commitment");
    if (call.operation !== "transfer") requireThat(BigInt(spend.fee) >= RELAYER_FEE, "fee_too_low");
    try {
      this.#ledger.verify(call);
    } catch (error) {
      console.error(`fixture relayer refused a proof: ${String(error)}`);
      throw new Refused("simulation_failed");
    }
    const transaction = randomBytes(32).toString("hex");
    this.#insert(this.#body(call), transaction);
    for (const nullifier of spend.nullifiers) this.#nullifiers.add(nullifier);
    this.#settle(transaction);
    return transaction;
  }

  advance(ledgers: number): void {
    this.#sequence += ledgers;
  }

  #settle(transaction: string): void {
    this.#settled.set(transaction, { ledger: this.#sequence, isSuccess: true });
  }

  #body(call: SpendCall): EventBody {
    const { nullifiers, commitments, withdrawal, fee, asset } = call.spend;
    if (call.operation === "transfer") {
      return { operation: "transfer", nullifiers, commitments, envelopes: call.envelopes };
    }
    if (call.operation === "withdraw") {
      const received = BigInt(withdrawal) - BigInt(fee);
      requireThat(this.exists(call.recipient) || (asset === NATIVE_ASSET && received >= NEW_ACCOUNT_MINIMUM), "simulation_failed");
      this.#balances.set(`${call.recipient}/${asset}`, this.balance(call.recipient, asset) + received);
      return { operation: "withdraw", nullifiers, commitments, asset, withdrawal, fee, recipient: call.recipient };
    }
    const { order } = call;
    const sold = BigInt(withdrawal) - BigInt(fee);
    const got = this.amountOut(asset, order.asset_out, sold);
    requireThat(got >= BigInt(order.minimum_out), "simulation_failed");
    this.#trade(asset, order.asset_out, sold, got);
    return {
      operation: "swap",
      nullifiers,
      commitments: [...commitments, this.#ledger.commitment(order.inner_out, got, order.asset_out)],
      asset_in: asset,
      asset_out: order.asset_out,
      withdrawal,
      fee,
      got: got.toString(),
      inner_out: order.inner_out,
    };
  }

  #trade(assetIn: number, assetOut: number, sold: bigint, got: bigint): void {
    this.#reserves.set(assetIn, (this.#reserves.get(assetIn) ?? 0n) + sold);
    this.#reserves.set(assetOut, (this.#reserves.get(assetOut) ?? 0n) - got);
  }

  #deposit(asset: number, amount: bigint, inner: string, transaction: string): void {
    const commitment = this.#ledger.commitment(inner, amount, asset);
    this.#insert({ operation: "deposit", asset, amount: amount.toString(), inner, commitment }, transaction);
  }

  #insert(body: EventBody, transaction: string): void {
    const commitments = body.operation === "deposit" ? [body.commitment] : body.commitments;
    const first = this.nextIndex;
    this.#ledger.append(commitments);
    for (const commitment of commitments.slice(0, 2)) this.#commitments.add(commitment);
    this.#roots.push(this.root);
    if (this.#roots.length > ROOT_HISTORY) this.#roots.shift();
    this.events.push({ first_leaf: first, ledger: this.#sequence, transaction, ...body } as PoolEvent);
  }

  #seed(): void {
    const digest = (): string => {
      for (;;) {
        const candidate = randomBytes(32);
        for (let byte = 3; byte < candidate.length; byte += 4) candidate[byte]! &= 0x3f;
        const text = candidate.toString("hex");
        if (wasm.FixtureLedger.isDigest(text)) return text;
      }
    };
    const hash = (): string => randomBytes(32).toString("hex");
    const pair = (): [string, string] => [digest(), digest()];
    const envelope = (): string => randomBytes(ENVELOPE_BYTES).toString("hex");
    const steps: (() => void)[] = [
      () => this.#deposit(1, 100n * UNIT, digest(), hash()),
      () => this.#deposit(2, 50n * UNIT, digest(), hash()),
      () => this.#deposit(1, 100n * UNIT, digest(), hash()),
      () => this.#seedSwap(1, 2, 25n * UNIT, pair(), pair(), digest(), hash()),
      () => this.#insert({ operation: "transfer", nullifiers: pair(), commitments: pair(), envelopes: [envelope(), envelope()] }, hash()),
      () => this.#deposit(1, 20n * UNIT, digest(), hash()),
      () => this.#seedSwap(2, 1, 10n * UNIT, pair(), pair(), digest(), hash()),
      () =>
        this.#insert(
          {
            operation: "withdraw",
            nullifiers: pair(),
            commitments: pair(),
            asset: 1,
            withdrawal: (10n * UNIT).toString(),
            fee: RELAYER_FEE.toString(),
            recipient: Keypair.random().publicKey(),
          },
          hash(),
        ),
      () => this.#deposit(2, 50n * UNIT, digest(), hash()),
    ];
    for (const step of steps) {
      step();
      this.#sequence += SEEDED_LEDGER_GAP;
    }
  }

  #seedSwap(
    assetIn: number,
    assetOut: number,
    amount: bigint,
    nullifiers: [string, string],
    change: [string, string],
    inner: string,
    transaction: string,
  ): void {
    const sold = amount - RELAYER_FEE;
    const got = this.amountOut(assetIn, assetOut, sold);
    this.#trade(assetIn, assetOut, sold, got);
    this.#insert(
      {
        operation: "swap",
        nullifiers,
        commitments: [...change, this.#ledger.commitment(inner, got, assetOut)],
        asset_in: assetIn,
        asset_out: assetOut,
        withdrawal: amount.toString(),
        fee: RELAYER_FEE.toString(),
        got: got.toString(),
        inner_out: inner,
      },
      transaction,
    );
  }
}

export const contractOf = (value: unknown): string => (value instanceof Address ? value.toString() : String(value));
