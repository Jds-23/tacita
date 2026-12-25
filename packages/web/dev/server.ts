import deployment from "../../../deployments/testnet.json";
import type { SpendCall } from "../src/wasm/client_wasm.js";
import { answerRpc } from "./rpc";
import { EXPIRY_LEDGERS, FAUCET_AMOUNT, FAUCET_ASSET, RELAYER_FEE, Refused, World } from "./world";

const DEFAULT_PORT = 8799;
const HOST = "127.0.0.1";
const MAXIMUM_EVENTS = 256;
const FAUCET_DEPOSITS = 90;
const HEADERS = {
  "access-control-allow-origin": "*",
  "access-control-allow-headers": "*",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "x-fixture": "true",
};

type Outage = "relayer" | "submit" | "indexer" | "late" | "nullifiers" | "faucet" | "faucetLimit" | "faucetAnswer";

const world = new World();
const outages = new Set<Outage>();
const INVENTED_NULLIFIERS = ["01".repeat(32), "02".repeat(32)];
let withheld: SpendCall | undefined;
let isStateRead = false;
const json = (value: unknown, status = 200): Response => Response.json(value, { status, headers: HEADERS });

function quote(operation: unknown, asset: unknown): Response {
  if (operation !== "transfer" && !deployment.assets.some(({ id }) => id === asset)) throw new Refused("unsupported_asset");
  return json({
    relayer: world.relayer,
    fee: operation === "transfer" ? "0" : RELAYER_FEE.toString(),
    expiry_ledger: world.ledger + EXPIRY_LEDGERS,
  });
}

function events(url: URL): Response {
  const from = Number(url.searchParams.get("from"));
  if (from > world.nextIndex) throw new Refused("out_of_range");
  const limit = Math.min(Number(url.searchParams.get("limit")), MAXIMUM_EVENTS);
  const known = world.events.filter((event) => event.first_leaf >= from).slice(0, limit);
  const isLying = outages.has("nullifiers");
  const told = known.map((event) => (isLying && event.operation !== "deposit" ? { ...event, nullifiers: INVENTED_NULLIFIERS } : event));
  return json({ next_index: world.nextIndex, events: told });
}

function landLate(method: string): void {
  if (withheld && isStateRead && method !== "simulateTransaction") {
    world.submit(withheld);
    world.advance(EXPIRY_LEDGERS + 1);
    withheld = undefined;
  }
  isStateRead = method === "simulateTransaction" || method === "getLedgerEntries";
}

async function faucet(request: Request): Promise<Response> {
  if (outages.has("faucet")) return json({ error: "unavailable" }, 503);
  if (request.method === "GET") {
    return json({
      network: deployment.network_id,
      pool: deployment.pool,
      account: world.faucet,
      asset: FAUCET_ASSET,
      amount: FAUCET_AMOUNT.toString(),
      remaining: FAUCET_DEPOSITS,
    });
  }
  if (outages.has("faucetAnswer")) return json({ error: "unavailable" }, 503);
  if (outages.has("faucetLimit")) return json({ error: "rate_limited" }, 429);
  const { asset, inner } = (await request.json()) as { asset: number; inner: string };
  return json({ transaction: world.give(asset, inner) });
}

async function rpc(request: Request): Promise<Response> {
  const { id, method, params } = (await request.json()) as { id: number; method: string; params?: Record<string, unknown> };
  try {
    landLate(method);
    return json({ jsonrpc: "2.0", id, result: answerRpc(method, params ?? {}, world) });
  } catch (error) {
    return json({ jsonrpc: "2.0", id, error: { code: -32603, message: String(error) } });
  }
}

async function control(request: Request): Promise<Response> {
  const { service, isDown } = (await request.json()) as { service: Outage; isDown: boolean };
  if (isDown) outages.add(service);
  else outages.delete(service);
  return json({ outages: [...outages] });
}

async function route(request: Request): Promise<Response> {
  if (request.method === "OPTIONS") return new Response(null, { status: 204, headers: HEADERS });
  const url = new URL(request.url);
  if (url.pathname === "/rpc") return rpc(request);
  if (url.pathname === "/outage") return control(request);
  if (url.pathname === "/expire") {
    world.advance(EXPIRY_LEDGERS + 1);
    return json({ ledger: world.ledger });
  }
  if (url.pathname === "/v1/faucet") return faucet(request);
  const service: Outage = ["/v1/quote", "/v1/submit"].includes(url.pathname) ? "relayer" : "indexer";
  if (outages.has(service)) return json({ error: "unavailable" }, 503);
  if (url.pathname === "/v1/quote") {
    const { operation, asset } = (await request.json()) as { operation: unknown; asset?: unknown };
    return quote(operation, asset);
  }
  if (url.pathname === "/v1/submit" && outages.has("submit")) throw new Refused("simulation_failed");
  if (url.pathname === "/v1/submit" && outages.has("late")) {
    withheld = (await request.json()) as SpendCall;
    throw new Refused("simulation_failed");
  }
  if (url.pathname === "/v1/submit") return json({ transaction: world.submit((await request.json()) as SpendCall) });
  if (url.pathname === "/v1/events") return events(url);
  if (url.pathname === "/v1/status") {
    return json({
      network: deployment.network_id,
      pool: deployment.pool,
      ledger: world.ledger,
      next_index: world.nextIndex,
      root: world.root,
    });
  }
  return json({ error: "malformed_request" }, 404);
}

const server = Bun.serve({
  hostname: HOST,
  port: Number(process.env.FIXTURE_PORT ?? DEFAULT_PORT),
  async fetch(request) {
    try {
      return await route(request);
    } catch (error) {
      if (error instanceof Refused) return json({ error: error.code }, 400);
      console.error(error);
      return json({ error: "malformed_request" }, 400);
    }
  },
});
console.log(`fixture relayer, faucet, indexer and RPC on http://${HOST}:${server.port}`);
