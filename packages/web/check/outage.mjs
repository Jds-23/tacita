import assert from "node:assert/strict";
import * as flows from "./flows.mjs";

const SETTLE_TIMEOUT = 60_000;
const RETURN_TIMEOUT = 90_000;
const LAG_LEDGERS = 50;
const LAG_SECONDS = 250;
const OTHER_PASSPHRASE = "Public Global Stellar Network ; September 2015";
const EVENTS_PER_PAGE = 1_000;
const NOISE_TOPIC = "AAAADwAAAAVub2lzZQAAAA==";
const VOID_VALUE = "AAAAAQ==";
const ZERO_HASH = "0".repeat(64);
const STEP_LIMIT = 40_000;
const ROOT_BYTES = 32;

export function stellarServers(deployment, fixture) {
  const origins = deployment.rpc_urls.map((url) => new URL(url).origin);
  const faults = new Map();
  const calls = [];
  const ask = async (body) => (await fetch(`${fixture}/rpc`, { method: "POST", body: JSON.stringify(body) })).json();
  return {
    origins,
    calls,
    serves: (origin) => origins.includes(origin),
    setFault: (position, fault) => (fault ? faults.set(origins[position], fault) : faults.delete(origins[position])),
    setAll(fault) {
      for (const position of origins.keys()) this.setFault(position, fault);
    },
    answered: (position, since) => calls.slice(since).filter((call) => call.origin === origins[position] && call.isWork),
    async answer(route) {
      const request = route.request();
      if (Object.keys(request.headers()).some((name) => name.startsWith("x-"))) return route.abort("accessdenied");
      const { origin } = new URL(request.url());
      const body = request.postDataJSON();
      calls.push({ origin, body, isWork: !["getHealth", "getNetwork"].includes(body.method) });
      const reply = (json, status = 200) =>
        route.fulfill({ status, json, headers: { "access-control-allow-origin": "*", "access-control-allow-headers": "content-type" } }).catch(() => undefined);
      const fault = faults.get(origin);
      return fault ? fault({ route, body, reply, ask: () => ask(body), origin }) : reply(await ask(body));
    },
  };
}

const down = ({ route }) => route.abort("connectionrefused");
const silent = () => undefined;
const brokenProxy = ({ reply }) => reply({ message: "bad gateway" }, 503);
const internalError = ({ reply, body }) => reply({ jsonrpc: "2.0", id: body.id, error: { code: -32603, message: "internal error" } });
const webPage = ({ route }) => route.fulfill({ status: 200, contentType: "text/html", headers: { "access-control-allow-origin": "*", "access-control-allow-headers": "content-type" }, body: "<html>maintenance</html>" });
const otherNetwork = async ({ reply, body, ask }) => {
  const answer = await ask();
  if (body.method === "getNetwork") answer.result.passphrase = OTHER_PASSPHRASE;
  return reply(answer);
};
const lagging = async ({ reply, body, ask }) => {
  const answer = await ask();
  answer.result.latestLedger -= LAG_LEDGERS;
  if (body.method === "getHealth") answer.result.latestLedgerCloseTime = String(Number(answer.result.latestLedgerCloseTime) - LAG_SECONDS);
  return reply(answer);
};
const onlyFor = (method, fault) => (call) => (call.body.method === method ? fault(call) : call.ask().then(call.reply));
const landedWithoutReply = onlyFor("sendTransaction", async ({ route, ask }) => {
  await ask();
  return route.abort("connectionrefused");
});
const refusedAsRepeated = onlyFor("sendTransaction", ({ reply, body }) =>
  reply({ jsonrpc: "2.0", id: body.id, result: { status: "ERROR", hash: ZERO_HASH, latestLedger: 1, latestLedgerCloseTime: "0" } }),
);

async function until(description, condition, timeout = SETTLE_TIMEOUT) {
  const deadline = performance.now() + timeout;
  while (!(await condition())) {
    assert.ok(performance.now() < deadline, `${description} did not happen`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

async function checkFirstServer({ openPage, servers, report }) {
  const faults = { "is down": down, "never answers": silent, "answers with status 503": brokenProxy, "answers with errors": internalError, "answers with a web page": webPage, "lags 50 ledgers": lagging, "serves another network": otherNetwork };
  for (const [name, fault] of Object.entries(faults)) {
    const stellar = servers();
    stellar.setFault(0, fault);
    const started = performance.now();
    const page = await openPage(stellar);
    await flows.createWallet(page);
    await flows.quoteSwap(page, "1");
    const elapsed = performance.now() - started;
    assert.ok(elapsed < STEP_LIMIT);
    assert.deepEqual(stellar.answered(0, 0), [], `a server that ${name} was used for work`);
    assert.ok(stellar.answered(1, 0).length > 0);
    assert.equal(await page.getByRole("alert").count(), 0);
    await page.context().close();
    report(`the first Stellar server ${name}: the second one answers, wallet and price ready after ${(elapsed / 1_000).toFixed(1)} s`);
  }
}

async function checkOutage({ openPage, servers, report }) {
  const stellar = servers();
  const page = await openPage(stellar);
  await flows.createWallet(page);
  await flows.deposit(page, "100");
  await page.evaluate(() => (globalThis.isSamePage = true));

  stellar.setAll(down);
  await page.locator('.sync[data-state="reconnecting"]', { hasText: "Reconnecting to Stellar" }).waitFor({ timeout: SETTLE_TIMEOUT });
  assert.equal(await flows.balance(page, "XLM"), 100);
  await page.getByText(/^Not current, from ledger \d+$/).first().waitFor();
  assert.equal(await page.getByRole("alert").count(), 0);
  await flows.pick(page, "Swap");
  await flows.amount(page, "5");
  await page.getByText("Reconnecting to Stellar. The price follows.").waitFor({ timeout: SETTLE_TIMEOUT });
  await page.getByRole("button", { name: "Review", exact: true }).click();
  await page.getByText("Reconnecting to Stellar. This continues by itself.").waitFor({ timeout: SETTLE_TIMEOUT });

  stellar.setFault(2, undefined);
  await page.getByRole("button", { name: "Prove and swap" }).waitFor({ timeout: SETTLE_TIMEOUT });
  await page.getByRole("button", { name: "Close" }).click();
  await flows.synced(page);
  await page.locator(".quote-output").waitFor();
  assert.equal(await page.getByText(/^Not current/).count(), 0);
  report("all Stellar servers down: the balance stays and is marked, then page, price and review recover without a reload");

  stellar.setAll(undefined);
  const since = stellar.calls.length;
  await until("the return to the first server", () => stellar.answered(0, since).length > 2, RETURN_TIMEOUT);
  assert.equal(await page.evaluate(() => globalThis.isSamePage), true);
  report("the page returns to the first server once it answers again");
  await page.context().close();
}

async function checkDelivery({ openPage, servers, report }) {
  const stellar = servers();
  const page = await openPage(stellar);
  await flows.createWallet(page);
  stellar.setFault(0, landedWithoutReply);
  stellar.setFault(1, refusedAsRepeated);
  await flows.deposit(page, "10");
  assert.equal(await flows.balance(page, "XLM"), 10);
  report("a deposit that landed without an answer is not reported as failed when the next server refuses the repeat");
  await page.context().close();

  const cut = servers();
  const second = await openPage(cut);
  await flows.createWallet(second);
  cut.setAll(onlyFor("sendTransaction", down));
  await flows.pick(second, "Deposit");
  await flows.amount(second, "10");
  await second.getByRole("button", { name: /^Connect/ }).click();
  await second.locator(".account-row").waitFor();
  const dialog = await flows.review(second);
  await dialog.getByRole("button", { name: /^Sign in/ }).click();
  await until("a second attempt to send", () => cut.calls.filter(({ body }) => body.method === "sendTransaction").length > cut.origins.length);
  assert.equal(await dialog.getByRole("alert").count(), 0);
  cut.setAll(undefined);
  await dialog.getByRole("heading", { name: /^Deposited/ }).waitFor({ timeout: SETTLE_TIMEOUT });
  const sent = new Set(cut.calls.filter(({ body }) => body.method === "sendTransaction").map(({ body }) => body.params.transaction));
  assert.equal(sent.size, 1, "another transaction was sent");
  await second.context().close();
  report("a deposit signed during an outage is sent again, unchanged, and lands once");
}

async function checkWrongState({ openPage, servers, report }) {
  const stellar = servers();
  const page = await openPage(stellar);
  await flows.createWallet(page);
  await flows.deposit(page, "10");
  const since = stellar.calls.length;
  let forged = 0;
  stellar.setFault(
    0,
    onlyFor("getLedgerEntries", async ({ reply, ask }) => {
      const answer = await ask();
      for (const entry of answer.result.entries) {
        const bytes = Buffer.from(entry.xdr, "base64");
        for (let position = 0; position + ROOT_BYTES <= bytes.length; position += 1) {
          if (bytes.subarray(position, position + 5).toString() === "roots") bytes.fill(1, position + 16 + ROOT_BYTES, position + 16 + 2 * ROOT_BYTES);
        }
        entry.xdr = bytes.toString("base64");
      }
      forged += 1;
      return reply(answer);
    }),
  );
  await until("a wrong pool state", () => forged > 0);
  await until("the move to the second server", () => stellar.answered(1, since).length > 0);
  await flows.synced(page);
  assert.equal(await flows.balance(page, "XLM"), 10);
  assert.equal(await page.getByRole("alert").count(), 0);
  await page.context().close();
  report("a server with a wrong pool root is left for the next one");
}

async function checkEventPages({ openPage, servers, setOutage, report }) {
  const stellar = servers();
  const cursors = new Map();
  const misplaced = [];
  const noise = (name, breaksAfterFirst) =>
    onlyFor("getEvents", ({ reply, body, route }) => {
      const { cursor } = body.params.pagination;
      if (cursor && cursors.get(cursor) !== name) misplaced.push(cursor);
      if (cursor && breaksAfterFirst) return route.abort("connectionrefused");
      const issued = `1-${name}${cursors.size}`;
      cursors.set(issued, name);
      const event = { type: "contract", ledger: 1, ledgerClosedAt: "", contractId: "", id: "1-1", operationIndex: 0, transactionIndex: 0, txHash: ZERO_HASH, inSuccessfulContractCall: true, topic: [NOISE_TOPIC], value: VOID_VALUE };
      const events = cursor ? [] : Array.from({ length: EVENTS_PER_PAGE }, () => event);
      return reply({ jsonrpc: "2.0", id: body.id, result: { events, cursor: issued, latestLedger: 0 } });
    });
  stellar.setFault(0, noise("first", true));
  stellar.setFault(1, noise("second", false));
  await setOutage("indexer", true);
  const page = await openPage(stellar);
  await flows.createWallet(page).catch(() => undefined);
  const pages = stellar.calls.filter(({ body }) => body.method === "getEvents").map(({ origin, body }) => [stellar.origins.indexOf(origin), Boolean(body.params.pagination.cursor)]);
  await setOutage("indexer", false);
  const change = pages.findIndex(([position]) => position === 1);
  assert.deepEqual(misplaced, [], "a cursor went to another server");
  assert.deepEqual(pages[0], [0, false]);
  assert.ok(pages.slice(0, change).some(([position, hasCursor]) => position === 0 && hasCursor));
  assert.deepEqual(pages.slice(change, change + 2), [[1, false], [1, true]], "the event read did not restart on the second server");
  await page.context().close();
  report("an event read that breaks between pages restarts on the next server");
}

export async function checkOutages(context) {
  await checkFirstServer(context);
  await checkOutage(context);
  await checkDelivery(context);
  await checkWrongState(context);
  await checkEventPages(context);
}
