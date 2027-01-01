import assert from "node:assert/strict";
import { execFile, spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";
import { promisify } from "node:util";
import { chromium } from "playwright-core";
import { Keypair, TransactionBuilder, scValToNative } from "@stellar/stellar-sdk";
import { checkConnect } from "./connect.mjs";
import * as flows from "./flows.mjs";
import { checkDeliveries, checkServerOutages, stellarServers } from "./outage.mjs";
import { checkWalletConnect } from "./walletconnect.mjs";

const PACKAGE = new URL("..", import.meta.url).pathname;
const DIST = join(PACKAGE, "dist");
const DIST_WITHOUT_FAUCET = join(PACKAGE, "../../target/web-without-faucet");
const DIST_WITH_LOCAL_RELAY = join(PACKAGE, "../../target/web-local-relay");
const SCREENSHOTS = join(PACKAGE, "../../target/web-screenshots");
const FIRST_FIXTURE_PORT = 8771;
const RELAY_ADDRESS = "127.0.0.1:8798";
const DEVELOPMENT_PORT = 5191;
const DEVELOPMENT_URL = `http://127.0.0.1:${DEVELOPMENT_PORT}`;
const CONCURRENT_GROUPS = 3;
const ONLY_FLAG = "--only=";
const FIXTURE_TRACES = [/fixture mode/i, /8799/, /127\.0\.0\.1:877\d/, /installFixtureExtension/, /fixture extension/i, /x-fixture/i];
const FORBIDDEN_CLAIMS = [/quantum[- ]safe/i, /128-bit post-quantum/i, /first post-quantum/i];
const CONTENT_TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const LIVE_FLAG = "--testnet";
const CONNECT_FLAG = "--connect";
const CONNECT_PAGE = "/connect.html";
const openerPolicy = (path) => (path === CONNECT_PAGE ? "unsafe-none" : "same-origin-allow-popups");
const DESKTOP = { width: 1280, height: 900 };
const PHONE = { width: 420, height: 844 };
const SMALL_PHONE = { width: 390, height: 844 };
const THEMES = ["light", "dark"];
const START_ATTEMPTS = 60;
const START_PAUSE = 250;
const PRICE_TOLERANCE = 0.01;
const PRICE_REFERENCE_DIVISOR = 10n;
const PRICE_FUNCTION = "router_get_amounts_out";
const ADDRESS_IN_URL = /[GC][A-Z2-7]{55}/;
const PAGE_HEADINGS = ["Overview", "Send", "Receive", "Shield", "Unshield", "Swap", "Connect", "Accounts", "Activity", "Settings"];

const deployment = JSON.parse(readFileSync(join(PACKAGE, "../../deployments/testnet.json"), "utf8"));
const processes = [];
const report = (text) => console.log(`ok ${text}`);
const run = promisify(execFile);

function start(command, parameters, environment = {}) {
  const child = spawn(command, parameters, { cwd: PACKAGE, env: { ...process.env, ...environment }, stdio: ["ignore", "ignore", "inherit"] });
  processes.push(child);
}

const build = (directory, environment) =>
  run("bunx", ["vite", "build", "--logLevel", "warn", "--outDir", directory, "--emptyOutDir"], { cwd: PACKAGE, env: { ...process.env, ...environment } });

let nextFixturePort = FIRST_FIXTURE_PORT;

async function startFixture() {
  const port = nextFixturePort;
  nextFixturePort += 1;
  const url = `http://127.0.0.1:${port}`;
  await assertFree(url);
  start("bun", ["dev/server.ts"], { FIXTURE_PORT: String(port) });
  await reachable(`${url}/v1/status`);
  return {
    port,
    url,
    setOutage: (service, isDown) => fetch(`${url}/outage`, { method: "POST", body: JSON.stringify({ service, isDown }) }),
    servers: () => stellarServers(deployment, url),
  };
}

async function reachable(url) {
  for (let attempt = 0; attempt < START_ATTEMPTS; attempt += 1) {
    if (await fetch(url).then((response) => response.ok, () => false)) return;
    await new Promise((resolve) => setTimeout(resolve, START_PAUSE));
  }
  throw new Error(`${url} did not start`);
}

async function assertFree(url) {
  const isTaken = await fetch(url).then(() => true, () => false);
  if (isTaken) throw new Error(`${url} is already in use`);
}

function files(directory) {
  return readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));
}

function checkBundle() {
  for (const path of files(DIST).filter((name) => /\.(js|html|css)$/.test(name))) {
    const text = readFileSync(path, "utf8");
    for (const trace of FIXTURE_TRACES) assert.doesNotMatch(text, trace, `${path} contains fixture code`);
    for (const claim of FORBIDDEN_CLAIMS) assert.doesNotMatch(text, claim, `${path} makes a forbidden claim`);
  }
  const refused = spawnSync("bunx", ["vite", "build", "--mode", "fixture", "--outDir", "../../target/web-refused"], { cwd: PACKAGE });
  assert.notEqual(refused.status, 0, "a fixture build must be refused");
  report("the production bundle has no fixture code and a fixture build is refused");
}

async function serveDistribution(directory = DIST) {
  const server = createServer((request, response) => {
    const path = new URL(request.url, "http://localhost").pathname;
    try {
      const body = readFileSync(join(directory, normalize(path === "/" ? "/index.html" : path)));
      response.writeHead(200, { "content-type": CONTENT_TYPES[extname(path) || ".html"] ?? "application/octet-stream", "cross-origin-opener-policy": openerPolicy(path) }).end(body);
    } catch {
      response.writeHead(404).end();
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return server;
}

async function forward(route, target) {
  const request = route.request();
  const response = await fetch(target, { method: request.method(), body: request.postData() ?? undefined });
  await route.fulfill({ status: response.status, headers: Object.fromEntries(response.headers), body: Buffer.from(await response.arrayBuffer()) });
}

async function productionPage(browser, url, { fixture, extension, hasFaucet = true, hasApps = false, stellar = fixture.servers() }) {
  const context = await browser.newContext({ viewport: DESKTOP, permissions: [] });
  await context.route((target) => target.origin !== new URL(url).origin && !target.protocol.startsWith("data"), (route) => {
    const target = new URL(route.request().url());
    if (stellar.serves(target.origin)) return stellar.answer(route);
    if (target.port === "8703" && hasFaucet) return forward(route, `${fixture.url}${target.pathname}`);
    if (["8701", "8702"].includes(target.port)) return forward(route, `${fixture.url}${target.pathname}${target.search}`);
    return hasApps && target.hostname === "127.0.0.1" ? route.continue() : route.abort();
  });
  if (extension) await context.addInitScript(extension);
  const page = await context.newPage();
  watchErrors(page);
  watchAddresses(page);
  await page.goto(url);
  return page;
}

function watchAddresses(page) {
  page.on("framenavigated", (frame) => {
    if (ADDRESS_IN_URL.test(frame.url())) pageErrors.push(`an account address is in the URL ${frame.url()}`);
  });
}

const pageErrors = [];
function watchErrors(page) {
  page.on("pageerror", (error) => pageErrors.push(String(error)));
  page.on("console", (message) => {
    if (message.type() === "error" && !/status of (400|429|503)|net::ERR_(CONNECTION_REFUSED|FAILED)/.test(message.text())) pageErrors.push(message.text());
  });
}

async function checkAccessibility(page, name) {
  await page.evaluate(readFileSync(join(PACKAGE, "node_modules/axe-core/axe.min.js"), "utf8"));
  const { violations } = await page.evaluate(() => globalThis.axe.run(document, { runOnly: ["wcag2a", "wcag2aa", "wcag21aa"] }));
  const summary = violations.map(({ id, nodes }) => `${id}: ${nodes.map(({ target }) => target.join(" ")).join(", ")}`);
  assert.deepEqual(summary, [], `${name} has accessibility problems`);
}

async function bundleExtension() {
  const built = spawnSync("bun", ["build", "src/fixture/extension.ts", "--target", "browser", "--format", "esm"], { cwd: PACKAGE, encoding: "utf8", maxBuffer: 1 << 26 });
  assert.equal(built.status, 0, built.stderr);
  return `(() => {${built.stdout.replace(/export\s*\{[\s\S]*?\};?\s*$/, "")}\ninstallFixtureExtension();})();`;
}

async function checkProduction(browser, { extension }) {
  const fixture = await startFixture();
  const { setOutage } = fixture;
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const alice = await productionPage(browser, url, { fixture, extension });
  await checkAccessibility(alice, "landing");
  await flows.createWallet(alice);
  const seed = await flows.readSeed(alice);
  assert.equal(await alice.locator(".fixture-banner").count(), 0);
  report("wallet created with a one-character password, history matches the root on chain");

  await flows.deposit(alice, "100");
  assert.equal(await flows.balance(alice, "XLM"), 100);
  report("deposit signed through the extension protocol");

  await flows.quoteSwap(alice, "25");
  await checkAccessibility(alice, "swap form");
  const swap = await flows.review(alice);
  await swap.getByRole("button", { name: "Prove and swap" }).waitFor();
  await checkAccessibility(alice, "review");
  const swapText = await flows.finish(swap, "Prove and swap", /^You bought/);
  const bought = Number(/You bought ([\d.]+)/.exec(swapText)[1]);
  assert.ok(Math.abs((await flows.balance(alice, "TUSDC")) - bought) < PRICE_TOLERANCE);
  assert.equal(await flows.balance(alice, "XLM"), 75);
  report(`private swap, ${/[\d.]+ kB, made here in \d+ ms/.exec(swapText)[0]}, accepted by the real verifier code`);

  const bob = await productionPage(browser, url, { fixture });
  await flows.createWallet(bob);
  const bobSeed = await flows.readSeed(bob);
  assert.notEqual(bobSeed, seed);
  await flows.publicSource(bob);
  await flows.varialButton(bob).click();
  await bob.getByText("was not found in this browser").waitFor();
  report("a missing browser wallet is explained");
  await flows.pick(bob, "Receive");
  const [download] = await Promise.all([bob.waitForEvent("download"), bob.getByRole("button", { name: "Save as file" }).click()]);
  const bobAddress = readFileSync(await download.path(), "utf8");

  await flows.transfer(alice, { value: "5", address: bobAddress.slice(0, -4) });
  await alice.getByText("This address cannot be used here").waitFor();
  assert.ok(await alice.getByRole("button", { name: "Correct the recipient", exact: true }).isDisabled());
  await flows.recipient(alice).fill(bobAddress);
  await alice.getByLabel("Memo, only the recipient can read it").fill("lunch");
  await alice.locator(".identity").waitFor();
  await flows.finish(await flows.review(alice), "Prove and send", /^Sent/);
  await flows.pick(bob, "Activity");
  await bob.getByText("Received 5 XLM").waitFor({ timeout: 30_000 });
  await bob.getByText("Memo: lunch").waitFor();
  report("private transfer received by a second wallet");

  await setOutage("submit", true);
  await flows.payOut(alice, { value: "10", payee: deployment.admin });
  const withdrawal = await flows.review(alice);
  await withdrawal.getByRole("button", { name: "Prove and withdraw" }).click();
  await withdrawal.getByRole("heading", { name: "Waiting, not confirmed" }).waitFor({ timeout: 30_000 });
  await withdrawal.getByText("may pay twice").waitFor();
  assert.match(await (await flows.overview(alice)).innerText(), /waiting until ledger \d+/);
  await setOutage("submit", false);
  await flows.finish(withdrawal, "Send the same proof again", /^Withdrawn/);
  assert.equal(await flows.balance(alice, "XLM"), 60);
  report("a refused spend waits with its notes reserved, and the same proof lands later");

  await checkUncertainSpends(fixture, alice, bob);

  await setOutage("relayer", true);
  await flows.payOut(alice, { value: "1", payee: deployment.admin });
  await flows.reviewButton(alice).click();
  await alice.getByText("The relayer is not available right now.").waitFor();
  await alice.getByRole("button", { name: "Close" }).click();
  await setOutage("relayer", false);
  report("an unavailable relayer is reported");

  await flows.pick(alice, "Activity");
  await alice.getByRole("radio", { name: "What everyone sees" }).check();
  await alice.getByText("Someone sent something").first().waitFor();
  assert.equal(await alice.locator(".record").getByText("lunch").count(), 0);
  await checkAccessibility(alice, "public record");
  await alice.getByRole("button", { name: "Lock" }).click();
  await flows.unlock(alice);
  assert.equal(await flows.balance(alice, "XLM"), 60);
  const restored = await productionPage(browser, url, { fixture });
  await flows.restoreWallet(restored, seed);
  assert.equal(await flows.balance(restored, "XLM"), 60);
  assert.equal(await flows.balance(restored, "TUSDC"), await flows.balance(alice, "TUSDC"));
  await flows.pick(restored, "Activity");
  assert.equal(await restored.locator(".record li").count(), 4);
  report("locking and restoring from the seed bring back balances and history");

  await setOutage("indexer", true);
  const isolated = await productionPage(browser, url, { fixture });
  await isolated.getByRole("button", { name: "Create a wallet" }).waitFor();
  await flows.restoreWallet(isolated, seed).catch(() => undefined);
  await isolated.locator('.sync[data-state="failed"]').waitFor();
  await setOutage("indexer", false);
  report("missing chain history is reported");

  server.close();
}

const recoveryGroup = (checks) => async (browser, { extension }) => {
  const fixture = await startFixture();
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  await checks({
    openPage: (stellar) => productionPage(browser, url, { fixture, extension, stellar }),
    servers: fixture.servers,
    setOutage: fixture.setOutage,
    report,
  });
  server.close();
};

async function checkAccounts(browser) {
  const fixture = await startFixture();
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const page = await productionPage(browser, url, { fixture });
  await flows.createWallet(page);
  const seed = await flows.readSeed(page);
  await flows.useFaucet(page);
  const account = await flows.newAccount(page);
  assert.match(account, /^G[A-Z2-7]{55}$/);
  await flows.accountHolds(page, account, "Not funded yet");
  const strip = page.locator(".account-strip");
  assert.equal(await strip.getByText("Not funded yet", { exact: true }).count(), 1);
  assert.equal(await strip.getByText("None", { exact: true }).count(), 2);
  assert.ok(await page.getByRole("button", { name: "Shield back", exact: true }).isDisabled());
  await flows.moveAccount(page, account, "Fund", "2");
  await flows.reviewButton(page).click();
  await page.getByText("Use at least 5 XLM").waitFor();
  assert.equal(await page.getByRole("dialog").count(), 0);
  await flows.amount(page, "20");
  await checkAccessibility(page, "accounts");
  const funding = await flows.review(page);
  await checkAccessibility(page, "funding review");
  await flows.finish(funding, "Prove and fund", /^Funded 20 XLM/);
  await flows.accountHolds(page, account, "19.998 XLM");
  assert.equal(await flows.balance(page, "XLM"), 80);
  report("a new disposable account is created by funding it from the sealed balance");

  await flows.moveAccount(page, account, "Shield back", "19.9");
  await flows.reviewButton(page).click();
  await page.getByText(/You can shield at most 18\.\d+ XLM/).waitFor();
  await page.getByRole("button", { name: "Close" }).click();
  await flows.moveAccount(page, account, "Shield back");
  await flows.finish(await flows.review(page), "Shield back", /^Shielded 18\.898 XLM/);
  assert.equal(await flows.balance(page, "XLM"), 98.898);
  report("the account shields its money back with its own key and keeps its reserve");

  await flows.openAccount(page, account);
  await page.getByRole("button", { name: "Export key" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Password", { exact: true }).fill("wrong");
  await dialog.getByRole("button", { name: "Show key" }).click();
  await dialog.getByText("This password does not open the wallet.").waitFor();
  await dialog.getByLabel("Password", { exact: true }).fill(flows.PASSPHRASE);
  await dialog.getByRole("button", { name: "Show key" }).click();
  const secret = await dialog.locator(".seed-text").textContent();
  assert.equal(Keypair.fromSecret(secret).publicKey(), account);
  await dialog.getByRole("button", { name: "Close" }).click();
  const unused = await flows.newAccount(page);
  assert.notEqual(unused, account);
  await page.reload();
  await flows.unlock(page);
  assert.equal(await (await flows.accounts(page)).count(), 2);

  const restored = await productionPage(browser, url, { fixture });
  await flows.restoreWallet(restored, seed);
  const found = await flows.accounts(restored);
  assert.equal(await found.count(), 1);
  assert.equal(await found.first().getAttribute("data-account"), account);
  assert.equal(await flows.newAccount(restored), unused);
  report("the exported key opens the account, and the seed alone finds funded accounts again");
  server.close();
}

function priceAmounts(calls) {
  return calls
    .filter(({ body }) => body.method === "simulateTransaction")
    .map(({ body }) => TransactionBuilder.fromXDR(body.params.transaction, deployment.network_passphrase).operations[0].func.invokeContract)
    .filter(({ functionName }) => functionName.toString() === PRICE_FUNCTION)
    .map(({ args }) => scValToNative(args[0]));
}

async function checkOverviewPrice(page, stellar) {
  const priced = deployment.assets.find(({ code }) => code === "TUSDC");
  const one = 10n ** BigInt(priced.decimals);
  const assets = await flows.overview(page);
  const shown = (await assets.locator(`[data-balance="${priced.code}"]`).textContent()).replaceAll(" ", "");
  const [whole, fraction = ""] = shown.split(".");
  const held = BigInt(whole + fraction.padEnd(priced.decimals, "0"));
  assert.ok(held > 0n && held !== one, "the wallet needs a balance that differs from one token");
  await flows.pick(page, "Activity");
  const since = stellar.calls.length;
  await flows.pick(page, "Overview");
  await page.getByText(/^Estimate: TUSDC at the swap price of 1 TUSDC/).waitFor();
  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await page.locator('button[aria-label="Refresh"]:enabled').waitFor();
  await page.getByText(/^Estimate: TUSDC/).waitFor();
  const asked = priceAmounts(stellar.calls.slice(since));
  assert.ok(asked.includes(one), "the overview asked for no price");
  assert.deepEqual(
    asked.filter((units) => units !== one && units !== one / PRICE_REFERENCE_DIVISOR),
    [],
    "the overview asked the price server for another amount",
  );
  report("the overview asks the price server for one whole token and its fixed reference amount, never for the balance");
}

async function checkSendRefusals(page, ownAddress, otherAddress) {
  await flows.transfer(page, { value: "1", address: ownAddress });
  await page.getByText("This is your own address.").waitFor();
  assert.ok(await page.getByRole("button", { name: "Enter another recipient", exact: true }).isDisabled());
  await flows.recipient(page).press("Enter");
  assert.equal(await page.getByRole("dialog").count(), 0);
  report("Send refuses the wallet's own address");

  await flows.recipient(page).fill(otherAddress);
  await page.getByLabel("Memo, only the recipient can read it").fill("lunch");
  await flows.recipient(page).fill(deployment.admin);
  await page.getByText("A public payment cannot carry your memo").waitFor();
  assert.ok(await page.getByRole("button", { name: "Remove the memo", exact: true }).isDisabled());
  await page.locator("[data-amount]").press("Enter");
  assert.equal(await page.getByRole("dialog").count(), 0);
  await checkAccessibility(page, "public payment with a memo");
  await page.getByRole("button", { name: "Remove memo", exact: true }).click();
  assert.ok(await page.getByRole("button", { name: "Review public payment", exact: true }).isEnabled());
  report("Send blocks a public payment while a memo is present");
}

async function atPage(page, name, hash) {
  await flows.heading(page, name);
  assert.equal(new URL(page.url()).hash, hash);
  assert.ok((await page.title()).startsWith(name));
}

async function checkPageKept(page) {
  for (const name of PAGE_HEADINGS) {
    await flows.pick(page, name);
    const { hash } = new URL(page.url());
    await page.getByRole("button", { name: "Lock", exact: true }).click();
    await flows.unlock(page);
    await atPage(page, name, hash);
  }
  report("every page is kept across lock and unlock");

  const account = await flows.newAccount(page);
  await flows.openAccount(page, account);
  await atPage(page, "Accounts", "#accounts/1");
  await page.reload();
  await flows.unlock(page);
  await atPage(page, "Accounts", "#accounts/1");
  await page.locator(".account-details code", { hasText: account }).waitFor();
  await flows.pick(page, "Swap");
  await page.reload();
  await flows.unlock(page);
  await atPage(page, "Swap", "#swap");
  report("the page and the account on it are kept across a reload");

  await flows.pick(page, "Send");
  await flows.pick(page, "Settings");
  await page.goBack();
  await atPage(page, "Send", "#send");
  await page.goBack();
  await atPage(page, "Swap", "#swap");
  await page.goForward();
  await atPage(page, "Send", "#send");
  report("the back button returns to the page before");
  return account;
}

async function checkNoAddressInUrl(page, account) {
  const visited = [];
  page.on("framenavigated", (frame) => visited.push(frame.url()));
  await flows.moveAccount(page, account, "Fund", "6");
  await flows.finish(await flows.review(page), "Prove and fund", /^Funded/);
  await flows.accountHolds(page, account, "XLM");
  await flows.pick(page, "Shield");
  await page.getByRole("button", { name: /^Account 1\b/ }).click();
  await page.locator("[data-amount]").waitFor();
  await flows.publicSource(page);
  await flows.publicAddress(page);
  await flows.publicSource(page);
  await flows.useVarial(page);
  await flows.publicAddress(page);
  await flows.payOut(page, { value: "1", payee: deployment.admin });
  await flows.overview(page);
  await page.locator(".accounts-card").getByRole("link", { name: "Account 1", exact: true }).click();
  await page.locator(".account-details code", { hasText: account }).waitFor();
  assert.ok(visited.length > 5);
  for (const url of visited) assert.doesNotMatch(url, ADDRESS_IN_URL, "an account address is in the URL");
  report("no account address reaches the URL from the account, shield, receive, unshield and overview pages");
}

async function checkPages(browser, { extension }) {
  const fixture = await startFixture();
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const other = await productionPage(browser, url, { fixture });
  await flows.createWallet(other);
  await flows.pick(other, "Receive");
  const [download] = await Promise.all([other.waitForEvent("download"), other.getByRole("button", { name: "Save as file" }).click()]);
  const otherAddress = readFileSync(await download.path(), "utf8");

  const stellar = fixture.servers();
  const page = await productionPage(browser, url, { fixture, extension, stellar });
  await flows.createWallet(page);
  await flows.useFaucet(page);
  await flows.quoteSwap(page, "25");
  await flows.finish(await flows.review(page), "Prove and swap", /^You bought/);
  await flows.pick(page, "Receive");
  const [own] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Save as file" }).click()]);

  await checkOverviewPrice(page, stellar);
  await checkSendRefusals(page, readFileSync(await own.path(), "utf8"), otherAddress);
  const account = await checkPageKept(page);
  await checkNoAddressInUrl(page, account);
  server.close();
}

const COUNT_VARIAL_REQUESTS = () => {
  globalThis.varialRequests = 0;
  window.addEventListener("message", ({ data }) => {
    if (data?.source === "FREIGHTER_EXTERNAL_MSG_REQUEST") globalThis.varialRequests += 1;
  });
};

const DECLINE_SIGNATURES = () => {
  window.addEventListener("message", (event) => {
    const { data } = event;
    if (data?.source !== "FREIGHTER_EXTERNAL_MSG_REQUEST" || data.type !== "SUBMIT_TRANSACTION") return;
    event.stopImmediatePropagation();
    window.postMessage({ source: "FREIGHTER_EXTERNAL_MSG_RESPONSE", messagedId: data.messageId, apiError: { code: -4, message: "declined" } }, window.location.origin);
  });
};

const sentTransactions = (calls) =>
  calls.filter(({ body }) => body.method === "sendTransaction").map(({ body }) => TransactionBuilder.fromXDR(body.params.transaction, deployment.network_passphrase));

async function assertNotDisposable(page, address, listed) {
  const cards = await flows.accounts(page);
  assert.equal(await cards.count(), listed);
  assert.equal(await cards.and(page.locator(`[data-account="${address}"]`)).count(), 0, "the public account is listed as a disposable account");
}

async function checkKeyExport(page, address) {
  await flows.pick(page, "Settings");
  await page.getByRole("button", { name: "Export key", exact: true }).click();
  const dialog = page.getByRole("dialog");
  assert.ok(await dialog.getByRole("button", { name: "Show key" }).isDisabled());
  await dialog.getByLabel("Password", { exact: true }).fill("wrong");
  await dialog.getByRole("button", { name: "Show key" }).click();
  await dialog.getByText("This password does not open the wallet.").waitFor();
  assert.equal(await dialog.locator(".seed-text").count(), 0);
  await dialog.getByLabel("Password", { exact: true }).fill(flows.PASSPHRASE);
  await dialog.getByRole("button", { name: "Show key" }).click();
  assert.equal(Keypair.fromSecret(await dialog.locator(".seed-text").textContent()).publicKey(), address);
  await dialog.getByRole("button", { name: "Close" }).click();
  report("the key of the public account needs the passphrase, and a wrong one is refused");
}

async function checkPublicAccount(browser, { extension }) {
  const fixture = await startFixture();
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const stellar = fixture.servers();
  const page = await productionPage(browser, url, { fixture, stellar, extension: `(${COUNT_VARIAL_REQUESTS})();${extension}` });
  await flows.createWallet(page);
  const seed = await flows.readSeed(page);
  await flows.useFaucet(page);
  const address = await flows.publicAddress(page);
  assert.match(address, /^G[A-Z2-7]{55}$/);
  await assertNotDisposable(page, address, 0);

  await flows.pick(page, "Unshield");
  await flows.chooseAsset(page, "XLM");
  await page.getByRole("button", { name: /^To my public account/ }).click();
  assert.equal(await page.getByLabel("To Stellar account").inputValue(), address);
  await flows.amount(page, "20");
  const withdrawal = await flows.review(page);
  assert.match(await withdrawal.innerText(), /Your public account[\s\S]*This account is public\. Everything done with it can be linked together\./);
  await flows.finish(withdrawal, "Prove and withdraw", /^Withdrawn/);
  assert.equal(await flows.balance(page, "XLM"), 80);
  report("the sealed balance unshields to the account in this wallet, and the review says it is public");

  await flows.publicSource(page);
  await flows.useBuiltIn(page);
  await flows.chooseAsset(page, "XLM");
  await flows.amount(page, "5");
  await flows.finish(await flows.review(page), "Sign and shield", /^Deposited 5 XLM/);
  assert.equal(await flows.balance(page, "XLM"), 85);
  assert.deepEqual(sentTransactions(stellar.calls).map(({ source }) => source), [address]);
  assert.equal(await page.evaluate(() => globalThis.varialRequests), 0, "Varial was asked about a deposit from this wallet");
  await flows.publicSource(page);
  await flows.useVarial(page);
  assert.ok((await page.evaluate(() => globalThis.varialRequests)) > 0, "requests to Varial are not counted");
  report("the account in this wallet shields without a single request to Varial");

  const account = await flows.newAccount(page);
  assert.notEqual(account, address);
  await assertNotDisposable(page, address, 1);
  await checkKeyExport(page, address);

  const restored = await productionPage(browser, url, { fixture });
  await flows.restoreWallet(restored, seed);
  assert.equal(await flows.publicAddress(restored), address);
  const cards = await flows.accounts(restored);
  assert.equal(await cards.and(restored.locator(`[data-account="${address}"]`)).count(), 0);
  report("the seed alone brings the same public address back, and it is never listed as a disposable account");

  const declining = fixture.servers();
  const refused = await productionPage(browser, url, { fixture, stellar: declining, extension: `(${DECLINE_SIGNATURES})();${extension}` });
  await flows.createWallet(refused);
  await flows.fillDeposit(refused, "10");
  const dialog = await flows.review(refused);
  await dialog.getByRole("button", { name: /^Sign in/ }).click();
  await dialog.getByText("The request was declined in Varial, or its window was closed. Nothing was sent.").waitFor();
  assert.equal(sentTransactions(declining.calls).length, 0);
  report("a signature refused in Varial sends nothing");
  server.close();
}

async function checkConnections(browser) {
  const fixture = await startFixture();
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const wallet = await productionPage(browser, url, { fixture, hasApps: true });
  const capture = (page, name) => page.screenshot({ path: join(SCREENSHOTS, `${name}.png`), fullPage: true });
  await checkConnect({ context: wallet.context(), wallet, url, directory: PACKAGE, deployment, checkAccessibility, watchErrors, capture, report });
  await wallet.context().close();
  server.close();
}

async function checkRelayedConnections(browser) {
  const fixture = await startFixture();
  await build(DIST_WITH_LOCAL_RELAY, { WEB_WALLETCONNECT_RELAY: `ws://${RELAY_ADDRESS}` });
  start("bun", ["dev/relay.ts"]);
  await reachable(`http://${RELAY_ADDRESS}`);
  const server = await serveDistribution(DIST_WITH_LOCAL_RELAY);
  const wallet = await productionPage(browser, `http://127.0.0.1:${server.address().port}/`, { fixture, hasApps: true });
  await flows.createWallet(wallet);
  const capture = (page, name) => page.screenshot({ path: join(SCREENSHOTS, `${name}.png`), fullPage: true });
  await checkWalletConnect({ context: wallet.context(), wallet, deployment, checkAccessibility, watchErrors, capture, report });
  await wallet.context().close();
  server.close();
}

const fillWithdrawal = (page, asset) => flows.payOut(page, { asset, value: "1", payee: deployment.admin });

async function startWithdrawal(page) {
  await fillWithdrawal(page, "XLM");
  const dialog = await flows.review(page);
  await dialog.getByRole("button", { name: "Prove and withdraw" }).click();
  return dialog;
}

async function checkUncertainSpends({ url, setOutage }, alice, bob) {
  await setOutage("late", true);
  const late = await startWithdrawal(bob);
  await late.getByRole("heading", { name: /^Withdrawn/ }).waitFor({ timeout: 30_000 });
  await late.getByRole("button", { name: "Done" }).click();
  await setOutage("late", false);
  report("a refused spend that lands just before it expires is not called expired");

  await setOutage("submit", true);
  const waiting = await startWithdrawal(alice);
  await waiting.getByRole("heading", { name: "Waiting, not confirmed" }).waitFor({ timeout: 30_000 });
  await waiting.getByRole("button", { name: "Close" }).click();
  await fillWithdrawal(alice, "TUSDC");
  await flows.reviewButton(alice).click();
  await alice.getByText("An earlier transaction was sent and may still land.").waitFor();
  await alice.getByRole("button", { name: "Close" }).click();
  await setOutage("submit", false);
  const assets = await flows.overview(alice);
  await assets.getByText(/waiting until ledger/).waitFor();
  await fetch(`${url}/expire`, { method: "POST" });
  await assets.getByText(/waiting until ledger/).waitFor({ state: "detached", timeout: 30_000 });
  report("another spend waits until the earlier one can no longer land");

  await setOutage("nullifiers", true);
  const contradicted = await startWithdrawal(bob);
  await bob.getByText("It was executed, do not make it again.").waitFor({ timeout: 30_000 });
  await contradicted.getByRole("button", { name: "Close" }).click();
  await setOutage("nullifiers", false);
  report("a spend whose outputs are in the pool counts as executed whatever nullifiers the indexer names");
}

async function checkPendingFaucet(browser, url, fixture) {
  const { setOutage } = fixture;
  const page = await productionPage(browser, url, { fixture });
  const inners = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && new URL(request.url()).port === "8703") inners.push(JSON.parse(request.postData()).inner);
  });
  await flows.createWallet(page);
  await setOutage("faucetAnswer", true);
  await flows.faucetButton(page).click();
  const dialog = page.getByRole("dialog");
  await dialog.locator('.steps li[data-state="now"]', { hasText: "The faucet signs" }).waitFor();
  await page.reload();
  await flows.unlock(page);
  await page.getByText("You asked for 100 XLM.").waitFor();
  assert.equal(await flows.faucetButton(page).count(), 0);
  await checkAccessibility(page, "pending faucet request");
  await page.getByRole("button", { name: "Ask again" }).click();
  await dialog.getByText("The faucet has not confirmed the deposit.").waitFor({ timeout: 30_000 });
  await setOutage("faucetAnswer", false);
  await dialog.getByRole("button", { name: "Try again" }).click();
  await dialog.getByRole("heading", { name: "Received 100 XLM" }).waitFor({ timeout: 30_000 });
  await dialog.getByRole("button", { name: "Done" }).click();
  assert.equal(await flows.balance(page, "XLM"), 100);
  assert.ok(inners.length > 2 && new Set(inners).size === 1, "a repeated faucet request used another inner");
  await flows.pick(page, "Shield");
  await flows.faucetButton(page).waitFor();
  report("a faucet request survives a reload and a silent faucet, and repeats the same deposit");
}

async function checkFaucet(browser) {
  const fixture = await startFixture();
  const { setOutage } = fixture;
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const page = await productionPage(browser, url, { fixture });
  await flows.createWallet(page);
  await page.getByText("Public: the faucet's account").waitFor();
  assert.ok(await flows.faucetButton(page).evaluate((button) => button.classList.contains("primary")));
  assert.equal(await flows.reviewButton(page).count(), 0);
  await checkAccessibility(page, "empty wallet");
  await flows.useFaucet(page);
  assert.equal(await flows.balance(page, "XLM"), 100);
  assert.equal(await page.locator(".faucet").count(), 0);
  await flows.pick(page, "Shield");
  assert.ok(await flows.faucetButton(page).evaluate((button) => button.classList.contains("secondary")));
  await flows.quoteSwap(page, "25");
  await flows.finish(await flows.review(page), "Prove and swap", /^You bought/);
  assert.equal(await flows.balance(page, "XLM"), 75);
  report("a new wallet gets 100 XLM from the faucet with one click and swaps from it");

  await flows.pick(page, "Shield");
  await setOutage("faucetLimit", true);
  const button = flows.faucetButton(page);
  await button.click();
  await page.getByText("The faucet has reached its limit for now.").waitFor();
  assert.equal(await flows.balance(page, "XLM"), 75);
  await setOutage("faucetLimit", false);
  await page.getByRole("dialog").getByRole("button", { name: "Try again" }).click();
  await page.getByRole("dialog").getByRole("heading", { name: "Received 100 XLM" }).waitFor();
  await page.getByRole("button", { name: "Done" }).click();
  assert.equal(await flows.balance(page, "XLM"), 175);
  await flows.pick(page, "Shield");
  await button.waitFor();
  await setOutage("faucet", true);
  await button.click();
  await page.getByText("The faucet is not available right now.").waitFor();
  await setOutage("faucet", false);
  await page.getByRole("button", { name: "Close" }).click();
  report("the faucet's limit and outage are explained, and a second deposit works");

  await checkPendingFaucet(browser, url, fixture);

  const alone = await productionPage(browser, url, { fixture, hasFaucet: false });
  await flows.createWallet(alone);
  await alone.getByText("The faucet is not running or cannot be reached.").waitFor();
  await flows.publicSource(alone);
  await flows.varialButton(alone).waitFor();
  server.close();
  await build(DIST_WITHOUT_FAUCET, { WEB_FAUCET_URL: "" });
  assert.doesNotMatch(readFileSync(join(DIST_WITHOUT_FAUCET, "index.html"), "utf8"), /8703/);
  const hidden = await serveDistribution(DIST_WITHOUT_FAUCET);
  const without = await productionPage(browser, `http://127.0.0.1:${hidden.address().port}/`, { fixture });
  await flows.createWallet(without);
  assert.equal(await without.locator(".faucet").count(), 0);
  await flows.pick(without, "Shield");
  assert.equal(await without.locator(".faucet").count(), 0);
  await flows.publicSource(without);
  await flows.varialButton(without).waitFor();
  assert.equal(await without.locator(".faucet").count(), 0);
  hidden.close();
  report("a faucet that is not running is explained, and a build without a faucet has no button");
}

async function checkTestnet(browser) {
  const server = await serveDistribution();
  const context = await browser.newContext({ viewport: DESKTOP });
  const page = await context.newPage();
  page.on("request", (request) => assert.doesNotMatch(request.postData() ?? "", /"method":"sendTransaction"/));
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  await flows.createWallet(page);
  await flows.pick(page, "Activity");
  await page.getByRole("radio", { name: "What everyone sees" }).check();
  const entries = await page.locator(".record li").count();
  assert.ok(entries > 0, "the testnet pool has no history");
  await flows.quoteSwap(page, "1");
  const price = await page.locator(".quote-output").textContent();
  await page.screenshot({ path: join(SCREENSHOTS, "testnet-read-only.png"), fullPage: true });
  await context.close();
  server.close();
  report(`read-only on the real testnet pool: ${entries} events match its root, 1 XLM quotes ${price}`);
}

async function inspect(page, name) {
  for (const [size, viewport, isAudited] of [["desktop", DESKTOP, true], ["phone", PHONE, true], ["small-phone", SMALL_PHONE, false]]) {
    await page.setViewportSize(viewport);
    for (const theme of THEMES) {
      await page.evaluate((value) => (document.documentElement.dataset.theme = value), theme);
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      assert.ok(overflow <= 0, `${name} scrolls sideways by ${overflow} pixels at ${viewport.width} px, ${theme}`);
      await page.screenshot({ path: join(SCREENSHOTS, `${name}-${size}-${theme}.png`), fullPage: true });
      if (isAudited) await checkAccessibility(page, `${name} at ${viewport.width} px, ${theme}`);
    }
  }
  await page.setViewportSize(DESKTOP);
}

async function inspectSend(page, account) {
  await flows.pick(page, "Send");
  await inspect(page, "send-asset");
  await flows.chooseAsset(page, "XLM");
  await inspect(page, "send-details");
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await flows.pick(page, "Receive");
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Save as file" }).click()]);
  await flows.transfer(page, { value: "1", address: readFileSync(await download.path(), "utf8") });
  await page.getByText("This is your own address.").waitFor();
  await inspect(page, "send-own-address");
  await flows.recipient(page).fill(account);
  await page.getByRole("button", { name: "Review public payment", exact: true }).waitFor();
  await inspect(page, "send-public");
}

async function inspectMoves(page) {
  await flows.pick(page, "Shield");
  await inspect(page, "shield-source");
  await flows.publicSource(page);
  await flows.useVarial(page);
  await inspect(page, "shield-asset");
  await flows.useBuiltIn(page);
  await inspect(page, "shield-asset-built-in");
  await flows.useVarial(page);
  await flows.chooseAsset(page, "XLM");
  await inspect(page, "shield-details");
  await flows.pick(page, "Unshield");
  await inspect(page, "unshield-asset");
  await flows.chooseAsset(page, "XLM");
  await inspect(page, "unshield-details");
  await flows.pick(page, "Receive");
  await inspect(page, "receive-private");
  await page.getByRole("button", { name: "Public", exact: true }).click();
  await page.locator(".receive-address").waitFor();
  await inspect(page, "receive-public");
  await page.getByRole("button", { name: "Use the account in this wallet", exact: true }).click();
  await page.getByText(/^In this wallet\./).waitFor();
  await inspect(page, "receive-public-built-in");
}

async function inspectAccounts(page) {
  await flows.accounts(page);
  await page.locator(".account-new").click();
  await page.getByRole("button", { name: "Create account", exact: true }).waitFor();
  await inspect(page, "account-create");
  const account = await flows.newAccount(page);
  await flows.moveAccount(page, account, "Fund", "10");
  await inspect(page, "account-detail");
  await flows.finish(await flows.review(page), "Prove and fund", /^Funded/);
  await flows.accounts(page);
  await inspect(page, "accounts");
  return account;
}

async function inspectMenu(page) {
  await page.setViewportSize(PHONE);
  await page.getByRole("button", { name: "Menu", exact: true }).click();
  for (const theme of THEMES) {
    await page.evaluate((value) => (document.documentElement.dataset.theme = value), theme);
    await page.screenshot({ path: join(SCREENSHOTS, `menu-phone-${theme}.png`) });
    await checkAccessibility(page, `menu at ${PHONE.width} px, ${theme}`);
  }
  await page.getByRole("button", { name: "Menu", exact: true }).click();
  await page.setViewportSize(DESKTOP);
}

async function checkFixtureMode(browser) {
  const fixture = await startFixture();
  start(join(PACKAGE, "node_modules/.bin/vite"), ["--mode", "fixture", "--port", String(DEVELOPMENT_PORT), "--strictPort"], { FIXTURE_PORT: String(fixture.port) });
  await reachable(DEVELOPMENT_URL);
  const context = await browser.newContext({ viewport: DESKTOP, reducedMotion: "reduce" });
  const page = await context.newPage();
  watchErrors(page);
  watchAddresses(page);
  await page.goto(DEVELOPMENT_URL);
  await page.getByText("Fixture mode.").waitFor();
  await inspect(page, "landing");
  await page.getByRole("button", { name: "Restore from a seed" }).click();
  await inspect(page, "restore");
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Create a wallet" }).click();
  const password = page.getByLabel("Password", { exact: true });
  assert.ok(await page.getByRole("button", { name: "Create wallet" }).isDisabled());
  await password.fill("1");
  assert.equal(await password.getAttribute("type"), "password");
  await page.getByRole("button", { name: "Show characters" }).click();
  assert.equal(await password.getAttribute("type"), "text");
  await inspect(page, "create");
  await page.getByRole("button", { name: "Hide characters" }).click();
  assert.equal(await password.getAttribute("type"), "password");
  report("the password field shows and hides what was typed");
  await page.getByRole("button", { name: "Cancel" }).click();
  await flows.createWallet(page);
  await flows.faucetButton(page).waitFor();
  await inspect(page, "empty");
  await page.getByRole("button", { name: "Lock", exact: true }).click();
  await inspect(page, "unlock");
  await flows.unlock(page);
  await flows.useFaucet(page);
  await flows.deposit(page, "100");
  await flows.quoteSwap(page, "25");
  await inspect(page, "swap");
  const dialog = await flows.review(page);
  await dialog.getByRole("button", { name: "Prove and swap" }).waitFor();
  await inspect(page, "review");
  await dialog.getByRole("button", { name: "Prove and swap" }).click();
  await dialog.getByRole("heading", { name: /^You bought/ }).waitFor();
  await inspect(page, "done");
  await dialog.getByRole("button", { name: "Done" }).click();
  await fixture.setOutage("submit", true);
  await flows.quoteSwap(page, "3");
  const refused = await flows.review(page);
  await refused.getByRole("button", { name: "Prove and swap" }).click();
  await refused.getByRole("heading", { name: "Waiting, not confirmed" }).waitFor();
  await inspect(page, "waiting");
  await fixture.setOutage("submit", false);
  await flows.finish(refused, "Send the same proof again", /^You bought/);
  const account = await inspectAccounts(page);
  await inspectSend(page, account);
  await inspectMoves(page);
  await flows.overview(page);
  await page.getByText(/^Estimate: TUSDC/).waitFor();
  await inspect(page, "overview");
  await page.getByRole("navigation", { name: "Overview views" }).getByRole("link", { name: "Activity" }).click();
  await page.locator(".record").waitFor();
  await inspect(page, "overview-activity");
  await flows.pick(page, "Activity");
  await inspect(page, "activity");
  await page.getByRole("radio", { name: "What everyone sees" }).check();
  await inspect(page, "record");
  await flows.pick(page, "Settings");
  await inspect(page, "settings");
  await page.getByRole("button", { name: "Export key", exact: true }).click();
  await inspect(page, "public-key-dialog");
  await page.getByRole("dialog").getByRole("button", { name: "Close" }).click();
  await flows.pick(page, "Connect");
  await inspect(page, "connect");
  await inspectMenu(page);
  await context.close();
  report("fixture mode is labelled in the interface, and every page passes the axe and width checks, light and dark");
}

const GROUPS = {
  recovery: recoveryGroup(checkServerOutages),
  delivery: recoveryGroup(checkDeliveries),
  connections: checkConnections,
  relayed: checkRelayedConnections,
  production: checkProduction,
  accounts: checkAccounts,
  public: checkPublicAccount,
  pages: checkPages,
  faucet: checkFaucet,
  fixture: checkFixtureMode,
};
const CONNECT_GROUPS = ["connections", "relayed"];

function chosenGroups() {
  const only = process.argv.find((argument) => argument.startsWith(ONLY_FLAG));
  const names = only ? only.slice(ONLY_FLAG.length).split(",") : process.argv.includes(CONNECT_FLAG) ? CONNECT_GROUPS : Object.keys(GROUPS);
  for (const name of names) assert.ok(Object.hasOwn(GROUPS, name), `there is no check group ${name}`);
  return names;
}

async function runGroup(browser, name, check, shared) {
  const contexts = [];
  const tracked = {
    newContext: async (options) => {
      const context = await browser.newContext(options);
      contexts.push(context);
      return context;
    },
  };
  const started = performance.now();
  try {
    await check(tracked, shared);
    console.log(`-- ${name} passed in ${((performance.now() - started) / 1_000).toFixed(0)} s`);
    return true;
  } catch (error) {
    const pages = contexts.flatMap((context) => context.pages()).filter((page) => !page.isClosed());
    for (const [index, page] of pages.entries()) await page.screenshot({ path: join(SCREENSHOTS, `failure-${name}-${index}.png`) }).catch(() => undefined);
    console.error(`-- ${name} failed after ${((performance.now() - started) / 1_000).toFixed(0)} s\n${error.stack ?? error}`);
    return false;
  } finally {
    await Promise.all(contexts.map((context) => context.close().catch(() => undefined)));
  }
}

async function runGroups(browser, names, shared) {
  const waiting = [...names];
  const failed = [];
  const work = async () => {
    for (let name = waiting.shift(); name !== undefined; name = waiting.shift()) {
      if (!(await runGroup(browser, name, GROUPS[name], shared))) failed.push(name);
    }
  };
  await Promise.all(Array.from({ length: CONCURRENT_GROUPS }, work));
  return failed;
}

process.on("unhandledRejection", (error) => pageErrors.push(`a check left a rejected promise: ${error.message ?? error}`));

rmSync(SCREENSHOTS, { recursive: true, force: true });
mkdirSync(SCREENSHOTS, { recursive: true });
let browser;
try {
  checkBundle();
  await Promise.all([DEVELOPMENT_URL, `http://${RELAY_ADDRESS}`].map(assertFree));
  const shared = { extension: await bundleExtension() };
  browser = await chromium.launch({ channel: "chrome", headless: true });
  const failed = await runGroups(browser, chosenGroups(), shared);
  if (process.argv.includes(LIVE_FLAG)) await checkTestnet(browser);
  assert.deepEqual(pageErrors, [], "the browser console has errors");
  assert.deepEqual(failed, [], "check groups failed");
  console.log(`screenshots in ${SCREENSHOTS}`);
} catch (error) {
  console.error(pageErrors.join("\n"));
  throw error;
} finally {
  await browser?.close();
  for (const child of processes) child.kill();
}
