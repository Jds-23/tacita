import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright-core";
import * as flows from "./flows.mjs";

const PACKAGE = new URL("..", import.meta.url).pathname;
const DIST = join(PACKAGE, "dist");
const SCREENSHOTS = join(PACKAGE, "../../target/web-screenshots");
const FIXTURE_URL = "http://127.0.0.1:8799";
const DEVELOPMENT_URL = "http://127.0.0.1:5180";
const FIXTURE_TRACES = [/fixture mode/i, /8799/, /installFixtureExtension/, /fixture extension/i, /x-fixture/i];
const FORBIDDEN_CLAIMS = [/quantum[- ]safe/i, /128-bit post-quantum/i, /first post-quantum/i];
const CONTENT_TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const LIVE_FLAG = "--testnet";
const DESKTOP = { width: 1280, height: 900 };
const PHONE = { width: 390, height: 844 };
const START_ATTEMPTS = 60;
const START_PAUSE = 250;
const PRICE_TOLERANCE = 0.01;

const deployment = JSON.parse(readFileSync(join(PACKAGE, "../../deployments/testnet.json"), "utf8"));
const processes = [];
const report = (text) => console.log(`ok ${text}`);

function start(command, parameters) {
  const child = spawn(command, parameters, { cwd: PACKAGE, stdio: ["ignore", "ignore", "inherit"] });
  processes.push(child);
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

const setOutage = (service, isDown) => fetch(`${FIXTURE_URL}/outage`, { method: "POST", body: JSON.stringify({ service, isDown }) });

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

async function serveDistribution() {
  const server = createServer((request, response) => {
    const path = new URL(request.url, "http://localhost").pathname;
    try {
      const body = readFileSync(join(DIST, normalize(path === "/" ? "/index.html" : path)));
      response.writeHead(200, { "content-type": CONTENT_TYPES[extname(path) || ".html"] ?? "application/octet-stream" }).end(body);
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

async function productionPage(browser, url, { extension } = {}) {
  const context = await browser.newContext({ viewport: DESKTOP, permissions: [] });
  await context.route((target) => target.origin !== new URL(url).origin && !target.protocol.startsWith("data"), (route) => {
    const target = new URL(route.request().url());
    if (target.origin === new URL(deployment.rpc_url).origin) return forward(route, `${FIXTURE_URL}/rpc`);
    if (["8701", "8702"].includes(target.port)) return forward(route, `${FIXTURE_URL}${target.pathname}${target.search}`);
    return route.abort();
  });
  if (extension) await context.addInitScript(extension);
  const page = await context.newPage();
  watchErrors(page);
  await page.goto(url);
  return page;
}

const pageErrors = [];
function watchErrors(page) {
  page.on("pageerror", (error) => pageErrors.push(String(error)));
  page.on("console", (message) => {
    if (message.type() === "error" && !/status of (400|503)/.test(message.text())) pageErrors.push(message.text());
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

async function checkProduction(browser) {
  const extension = await bundleExtension();
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const alice = await productionPage(browser, url, { extension });
  await checkAccessibility(alice, "landing");
  const seed = await flows.createWallet(alice);
  assert.equal(await alice.locator(".fixture-banner").count(), 0);
  report("wallet created with a checked backup, history matches the root on chain");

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

  const bob = await productionPage(browser, url);
  const bobSeed = await flows.createWallet(bob);
  assert.notEqual(bobSeed, seed);
  await flows.pick(bob, "Deposit");
  await bob.getByRole("button", { name: /^Connect/ }).click();
  await bob.getByText("was not found in this browser").waitFor();
  report("a missing browser wallet is explained");
  const [download] = await Promise.all([bob.waitForEvent("download"), bob.getByRole("button", { name: "Save as file" }).click()]);
  const bobAddress = readFileSync(await download.path(), "utf8");

  await flows.pick(alice, "Send");
  await flows.amount(alice, "5");
  await alice.getByLabel("Recipient's private address").fill(bobAddress.slice(0, -4));
  await alice.getByText("This address cannot be used here").waitFor();
  await alice.getByLabel("Recipient's private address").fill(bobAddress);
  await alice.getByLabel("Memo, only the recipient can read it").fill("lunch");
  await alice.locator(".identity").waitFor();
  await flows.finish(await flows.review(alice), "Prove and send", /^Sent/);
  await bob.getByText("Received 5 XLM").waitFor({ timeout: 30_000 });
  await bob.getByText("Memo: lunch").waitFor();
  report("private transfer received by a second wallet");

  await setOutage("submit", true);
  await flows.pick(alice, "Withdraw");
  await flows.amount(alice, "10");
  await alice.getByLabel("To Stellar account").fill(deployment.admin);
  const withdrawal = await flows.review(alice);
  await withdrawal.getByRole("button", { name: "Prove and withdraw" }).click();
  await withdrawal.getByRole("heading", { name: "Waiting, not confirmed" }).waitFor({ timeout: 30_000 });
  await withdrawal.getByText("may pay twice").waitFor();
  assert.match(await alice.locator(".balances").innerText(), /waiting until ledger \d+/);
  await setOutage("submit", false);
  await flows.finish(withdrawal, "Send the same proof again", /^Withdrawn/);
  assert.equal(await flows.balance(alice, "XLM"), 60);
  report("a refused spend waits with its notes reserved, and the same proof lands later");

  await checkUncertainSpends(alice, bob);

  await setOutage("relayer", true);
  await flows.amount(alice, "1");
  await alice.getByRole("button", { name: "Review", exact: true }).click();
  await alice.getByText("The relayer refused: it is not available right now.").waitFor();
  await alice.getByRole("button", { name: "Close" }).click();
  await setOutage("relayer", false);
  report("an unavailable relayer is reported");

  await alice.getByRole("radio", { name: "What everyone sees" }).check();
  await alice.getByText("Someone sent something").first().waitFor();
  assert.equal(await alice.locator(".record").getByText("lunch").count(), 0);
  await checkAccessibility(alice, "public record");
  await alice.getByRole("button", { name: "Lock" }).click();
  await flows.unlock(alice);
  assert.equal(await flows.balance(alice, "XLM"), 60);
  const restored = await productionPage(browser, url);
  await flows.restoreWallet(restored, seed);
  assert.equal(await flows.balance(restored, "XLM"), 60);
  assert.equal(await flows.balance(restored, "TUSDC"), await flows.balance(alice, "TUSDC"));
  assert.equal(await restored.locator(".record li").count(), 4);
  report("locking and restoring from the seed bring back balances and history");

  await setOutage("indexer", true);
  const isolated = await productionPage(browser, url);
  await isolated.getByRole("button", { name: "Create a wallet" }).waitFor();
  await flows.restoreWallet(isolated, seed).catch(() => undefined);
  await isolated.locator('.sync[data-state="failed"]').waitFor();
  await setOutage("indexer", false);
  report("missing chain history is reported");
  server.close();
}

async function fillWithdrawal(page, asset) {
  await flows.pick(page, "Withdraw");
  await page.getByRole("combobox").first().selectOption({ label: asset });
  await flows.amount(page, "1");
  await page.getByLabel("To Stellar account").fill(deployment.admin);
}

async function startWithdrawal(page) {
  await fillWithdrawal(page, "XLM");
  const dialog = await flows.review(page);
  await dialog.getByRole("button", { name: "Prove and withdraw" }).click();
  return dialog;
}

async function checkUncertainSpends(alice, bob) {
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
  await alice.getByRole("button", { name: "Review", exact: true }).click();
  await alice.getByText("An earlier transaction was sent and may still land.").waitFor();
  await alice.getByRole("button", { name: "Close" }).click();
  await setOutage("submit", false);
  await fetch(`${FIXTURE_URL}/expire`, { method: "POST" });
  await alice.locator(".balances").getByText(/waiting until ledger/).waitFor({ state: "detached", timeout: 30_000 });
  report("another spend waits until the earlier one can no longer land");

  await setOutage("nullifiers", true);
  const contradicted = await startWithdrawal(bob);
  await bob.getByText("It was executed, do not make it again.").waitFor({ timeout: 30_000 });
  await contradicted.getByRole("button", { name: "Close" }).click();
  await setOutage("nullifiers", false);
  report("a spend whose outputs are in the pool counts as executed whatever nullifiers the indexer names");
}

async function checkTestnet(browser) {
  const server = await serveDistribution();
  const context = await browser.newContext({ viewport: DESKTOP });
  const page = await context.newPage();
  page.on("request", (request) => assert.doesNotMatch(request.postData() ?? "", /"method":"sendTransaction"/));
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  await flows.createWallet(page);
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

async function capture(page, name, theme, size) {
  await page.evaluate((value) => (document.documentElement.dataset.theme = value), theme);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  assert.ok(overflow <= 0, `${name} scrolls sideways by ${overflow} pixels`);
  await page.screenshot({ path: join(SCREENSHOTS, `${name}-${size}-${theme}.png`), fullPage: true });
}

async function captureAll(page, name) {
  for (const [size, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
    await page.setViewportSize(viewport);
    for (const theme of ["light", "dark"]) await capture(page, name, theme, size);
  }
  await page.setViewportSize(DESKTOP);
}

async function checkFixtureMode(browser) {
  start("bunx", ["vite", "--mode", "fixture", "--strictPort"]);
  await reachable(DEVELOPMENT_URL);
  const context = await browser.newContext({ viewport: DESKTOP });
  const page = await context.newPage();
  watchErrors(page);
  await page.goto(DEVELOPMENT_URL);
  await page.getByText("Fixture mode.").waitFor();
  await captureAll(page, "landing");
  await page.getByRole("button", { name: "Create a wallet" }).click();
  await page.locator(".seed").waitFor();
  await captureAll(page, "backup");
  await page.getByRole("button", { name: "Cancel" }).click();
  await flows.createWallet(page);
  await flows.deposit(page, "100");
  await flows.quoteSwap(page, "25");
  await captureAll(page, "swap");
  const dialog = await flows.review(page);
  await dialog.getByRole("button", { name: "Prove and swap" }).waitFor();
  await captureAll(page, "review");
  await dialog.getByRole("button", { name: "Prove and swap" }).click();
  await dialog.getByRole("heading", { name: /^You bought/ }).waitFor();
  await captureAll(page, "done");
  await dialog.getByRole("button", { name: "Done" }).click();
  await setOutage("submit", true);
  await flows.quoteSwap(page, "3");
  const refused = await flows.review(page);
  await refused.getByRole("button", { name: "Prove and swap" }).click();
  await refused.getByRole("heading", { name: "Waiting, not confirmed" }).waitFor();
  await captureAll(page, "waiting");
  await setOutage("submit", false);
  await flows.finish(refused, "Send the same proof again", /^You bought/);
  await flows.pick(page, "Send");
  await page.getByRole("radio", { name: "What everyone sees" }).check();
  await captureAll(page, "record");
  await context.close();
  report("fixture mode is labelled in the interface");
}

rmSync(SCREENSHOTS, { recursive: true, force: true });
mkdirSync(SCREENSHOTS, { recursive: true });
let browser;
try {
  checkBundle();
  await Promise.all([assertFree(FIXTURE_URL), assertFree(DEVELOPMENT_URL)]);
  start("bun", ["dev/server.ts"]);
  await reachable(`${FIXTURE_URL}/v1/status`);
  browser = await chromium.launch({ channel: "chrome", headless: true });
  await checkProduction(browser);
  await checkFixtureMode(browser);
  if (process.argv.includes(LIVE_FLAG)) await checkTestnet(browser);
  assert.deepEqual(pageErrors, [], "the browser console has errors");
  console.log(`screenshots in ${SCREENSHOTS}`);
} catch (error) {
  const pages = browser?.contexts().flatMap((context) => context.pages()) ?? [];
  for (const [index, page] of pages.entries()) await page.screenshot({ path: join(SCREENSHOTS, `failure-${index}.png`) });
  console.error(pageErrors.join("\n"));
  throw error;
} finally {
  await browser?.close();
  for (const child of processes) child.kill();
}
