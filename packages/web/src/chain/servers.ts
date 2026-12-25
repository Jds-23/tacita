import { rpc } from "@stellar/stellar-sdk";
import { endpoints, network } from "../config";
import { Unreachable } from "../errors";

const REQUEST_TIMEOUT_MILLISECONDS = 8_000;
const CHECK_TIMEOUT_MILLISECONDS = 4_000;
const CHECK_PERIOD_MILLISECONDS = 10_000;
const FAST_FAILURE_MILLISECONDS = 2_000;
const RETRY_PAUSE_MILLISECONDS = 300;
const READ_ATTEMPTS = 2;
const SHORTEST_REST_MILLISECONDS = 15_000;
const LONGEST_REST_MILLISECONDS = 60_000;
const MAXIMUM_LAG_LEDGERS = 6;
const SUSPICIOUS_AGE_MILLISECONDS = 60_000;
const SURVEY_PERIOD_MILLISECONDS = 30_000;
const OBSERVATION_LIFETIME_MILLISECONDS = 90_000;
const MILLISECONDS_PER_SECOND = 1_000;

type Health = rpc.Api.GetHealthResponse & { readonly latestLedgerCloseTime?: string };
type Request<Answer> = (server: rpc.Server) => Promise<Answer>;

export type Distrust = (reason: unknown) => void;
export type Ask = <Answer>(request: Request<Answer>, attempts?: number) => Promise<Answer>;

export class ServerFailed extends Error {}

export const pause = (milliseconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));

function connect(url: string, timeout: number): rpc.Server {
  const server = new rpc.Server(url, { allowHttp: new URL(url).protocol === "http:", timeout });
  Object.assign(server.httpClient.defaults, { headers: {}, maxRedirects: 0 });
  return server;
}

let surveyedAt = Number.NEGATIVE_INFINITY;
let surveying: Promise<void> | undefined;

class StellarServer {
  readonly #reads: rpc.Server;
  readonly #checks: rpc.Server;
  readonly #host: string;
  #isUsable = true;
  #checkedAt = Number.NEGATIVE_INFINITY;
  #restsUntil = 0;
  #rest = SHORTEST_REST_MILLISECONDS;
  #checking: Promise<boolean> | undefined;
  #observed = { ledger: 0, at: Number.NEGATIVE_INFINITY };

  constructor(url: string) {
    this.#reads = connect(url, REQUEST_TIMEOUT_MILLISECONDS);
    this.#checks = connect(url, CHECK_TIMEOUT_MILLISECONDS);
    this.#host = new URL(url).host;
  }

  get isUsable(): boolean {
    return this.#isUsable;
  }

  get observedLedger(): number {
    return performance.now() - this.#observed.at < OBSERVATION_LIFETIME_MILLISECONDS ? this.#observed.ledger : 0;
  }

  get isRested(): boolean {
    return performance.now() >= this.#restsUntil;
  }

  readonly ask: Ask = async (request, attempts = READ_ATTEMPTS) => {
    let failure: unknown;
    for (let attempt = 0; attempt < attempts; attempt += 1) {
      if (attempt > 0) await pause(RETRY_PAUSE_MILLISECONDS);
      const started = performance.now();
      try {
        return await request(this.#reads);
      } catch (error) {
        failure = error;
        if (performance.now() - started > FAST_FAILURE_MILLISECONDS) break;
      }
    }
    throw new ServerFailed(`${this.#host} did not answer`, { cause: failure });
  };

  readonly fail: Distrust = (reason) => {
    if (this.#isUsable) console.warn(`${this.#host} is skipped for now`, reason);
    if (!this.#isUsable && !this.isRested) return;
    this.#isUsable = false;
    this.#restsUntil = performance.now() + this.#rest;
    this.#rest = Math.min(this.#rest * 2, LONGEST_REST_MILLISECONDS);
  };

  succeed(): void {
    this.#rest = SHORTEST_REST_MILLISECONDS;
  }

  check(): Promise<boolean> {
    if (this.#isUsable && performance.now() - this.#checkedAt < CHECK_PERIOD_MILLISECONDS) return Promise.resolve(true);
    this.#checking ??= this.#check().finally(() => (this.#checking = undefined));
    return this.#checking;
  }

  async observe(): Promise<Health> {
    const [{ passphrase }, health] = await Promise.all([this.#checks.getNetwork(), this.#checks.getHealth() as Promise<Health>]);
    if (passphrase !== network.passphrase) throw new Error("it serves another network");
    if (!Number.isSafeInteger(health.latestLedger)) throw new Error("its health answer is malformed");
    this.#observed = { ledger: health.latestLedger, at: performance.now() };
    return health;
  }

  async #check(): Promise<boolean> {
    try {
      const { latestLedger, latestLedgerCloseTime } = await this.observe();
      if (mayBeOld(latestLedgerCloseTime)) await survey(this);
      const highestLedger = Math.max(...servers.map((server) => server.observedLedger));
      if (latestLedger + MAXIMUM_LAG_LEDGERS < highestLedger) throw new Error(`it is at ledger ${latestLedger}, the network is at ${highestLedger}`);
    } catch (error) {
      this.fail(error);
      return false;
    }
    this.#checkedAt = performance.now();
    this.#isUsable = true;
    return true;
  }
}

const servers = endpoints.rpc.map((url) => new StellarServer(url));

const mayBeOld = (closeTime: string | undefined): boolean =>
  !(Date.now() - Number(closeTime) * MILLISECONDS_PER_SECOND <= SUSPICIOUS_AGE_MILLISECONDS);

function survey(asking: StellarServer): Promise<void> {
  if (!surveying && performance.now() - surveyedAt < SURVEY_PERIOD_MILLISECONDS) return Promise.resolve();
  surveying ??= Promise.allSettled(servers.filter((server) => server !== asking).map((server) => server.observe())).then(() => {
    surveyedAt = performance.now();
    surveying = undefined;
  });
  return surveying;
}

async function choose(tried: ReadonlySet<StellarServer>): Promise<StellarServer | undefined> {
  const resting: StellarServer[] = [];
  for (const server of servers) {
    if (tried.has(server)) continue;
    if (!server.isUsable) resting.push(server);
    else if (await server.check()) {
      for (const preferred of resting) if (preferred.isRested) void preferred.check();
      return server;
    }
  }
  const checks = resting.map(async (server) => {
    if (!(await server.check())) throw new ServerFailed();
    return server;
  });
  return Promise.any(checks).catch(() => undefined);
}

export async function onOneServer<Answer>(work: (ask: Ask, distrust: Distrust) => Promise<Answer>): Promise<Answer> {
  const tried = new Set<StellarServer>();
  while (tried.size < servers.length) {
    const server = await choose(tried);
    if (!server) break;
    tried.add(server);
    try {
      const answer = await work(server.ask, server.fail);
      server.succeed();
      return answer;
    } catch (error) {
      if (!(error instanceof ServerFailed)) throw error;
      server.fail(error.cause ?? error.message);
    }
  }
  throw new Unreachable("Stellar RPC");
}
