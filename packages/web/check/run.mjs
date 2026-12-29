import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright-core";
import { Keypair } from "@stellar/stellar-sdk";
import { checkConnect } from "./connect.mjs";
import * as flows from "./flows.mjs";
import { checkOutages, stellarServers } from "./outage.mjs";
import { checkWalletConnect } from "./walletconnect.mjs";

const PACKAGE = new URL("..", import.meta.url).pathname;
const DIST = join(PACKAGE, "dist");
const DIST_WITHOUT_FAUCET = join(PACKAGE, "../../target/web-without-faucet");
const DIST_WITH_LOCAL_RELAY = join(PACKAGE, "../../target/web-local-relay");
const SCREENSHOTS = join(PACKAGE, "../../target/web-screenshots");
const FIXTURE_URL = "http://127.0.0.1:8799";
const RELAY_ADDRESS = "127.0.0.1:8798";
const DEVELOPMENT_URL = "http://127.0.0.1:5180";
const FIXTURE_TRACES = [/fixture mode/i, /8799/, /installFixtureExtension/, /fixture extension/i, /x-fixture/i];
const FORBIDDEN_CLAIMS = [/quantum[- ]safe/i, /128-bit post-quantum/i, /first post-quantum/i];
const CONTENT_TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const LIVE_FLAG = "--testnet";
const CONNECT_FLAG = "--connect";
const CONNECT_PAGE = "/connect.html";
const openerPolicy = (path) => (path === CONNECT_PAGE ? "unsafe-none" : "same-origin-allow-popups");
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

async function productionPage(browser, url, { extension, hasFaucet = true, hasApps = false, stellar = stellarServers(deployment, FIXTURE_URL) } = {}) {
  const context = await browser.newContext({ viewport: DESKTOP, permissions: [] });
  await context.route((target) => target.origin !== new URL(url).origin && !target.protocol.startsWith("data"), (route) => {
    const target = new URL(route.request().url());
    if (stellar.serves(target.origin)) return stellar.answer(route);
    if (target.port === "8703" && hasFaucet) return forward(route, `${FIXTURE_URL}${target.pathname}`);
    if (["8701", "8702"].includes(target.port)) return forward(route, `${FIXTURE_URL}${target.pathname}${target.search}`);
    return hasApps && target.hostname === "127.0.0.1" ? route.continue() : route.abort();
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

  await checkAccounts(browser, url);

  await checkUncertainSpends(alice, bob);

  await setOutage("relayer", true);
  await flows.amount(alice, "1");
  await alice.getByRole("button", { name: "Review", exact: true }).click();
  await alice.getByText("The relayer is not available right now.").waitFor();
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

  await checkOutages({
    openPage: (stellar) => productionPage(browser, url, { extension, stellar }),
    servers: () => stellarServers(deployment, FIXTURE_URL),
    setOutage,
    report,
  });
  server.close();
}

async function checkAccounts(browser, url) {
  const page = await productionPage(browser, url);
  const seed = await flows.createWallet(page);
  await flows.useFaucet(page);
  const account = await flows.newAccount(page);
  assert.match(account, /^G[A-Z2-7]{55}$/);
  await flows.accountHolds(page, account, "Not funded yet");
  assert.ok(await flows.accountRow(page).getByRole("button", { name: "Shield back" }).isDisabled());
  await flows.moveAccount(page, account, "Fund", "2");
  await page.getByRole("button", { name: "Review", exact: true }).click();
  await page.getByText("Use at least 5 XLM").waitFor();
  await flows.amount(page, "20");
  await checkAccessibility(page, "accounts");
  const funding = await flows.review(page);
  await checkAccessibility(page, "funding review");
  await flows.finish(funding, "Prove and fund", /^Funded 20 XLM/);
  await flows.accountHolds(page, account, "19.998 XLM");
  assert.equal(await flows.balance(page, "XLM"), 80);
  report("a new disposable account is created by funding it from the sealed balance");

  await flows.moveAccount(page, account, "Shield back", "19.9");
  await page.getByRole("button", { name: "Review", exact: true }).click();
  await page.getByText(/You can shield at most 18\.\d+ XLM/).waitFor();
  await page.getByRole("button", { name: "Close" }).click();
  await flows.moveAccount(page, account, "Shield back");
  await flows.finish(await flows.review(page), "Shield back", /^Shielded 18\.898 XLM/);
  assert.equal(await flows.balance(page, "XLM"), 98.898);
  report("the account shields its money back with its own key and keeps its reserve");

  await flows.accountRow(page).getByRole("button", { name: "Export key" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Passphrase").fill("wrong");
  await dialog.getByRole("button", { name: "Show key" }).click();
  await dialog.getByText("This passphrase does not open the wallet.").waitFor();
  await dialog.getByLabel("Passphrase").fill(flows.PASSPHRASE);
  await dialog.getByRole("button", { name: "Show key" }).click();
  const secret = await dialog.locator(".seed-text").textContent();
  assert.equal(Keypair.fromSecret(secret).publicKey(), account);
  await dialog.getByRole("button", { name: "Close" }).click();
  const unused = await flows.newAccount(page);
  assert.notEqual(unused, account);
  await page.reload();
  await flows.unlock(page);
  await flows.pick(page, "Accounts");
  assert.equal(await page.locator("[data-account]").count(), 2);

  const restored = await productionPage(browser, url);
  await flows.restoreWallet(restored, seed);
  await flows.pick(restored, "Accounts");
  assert.equal(await restored.locator("[data-account]").count(), 1);
  assert.equal(await flows.accountRow(restored).getAttribute("data-account"), account);
  assert.equal(await flows.newAccount(restored), unused);
  report("the exported key opens the account, and the seed alone finds funded accounts again");
  await page.context().close();
  await restored.context().close();
}

async function checkConnections(browser) {
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const wallet = await productionPage(browser, url, { hasApps: true });
  const capture = (page, name) => page.screenshot({ path: join(SCREENSHOTS, `${name}.png`), fullPage: true });
  await checkConnect({ context: wallet.context(), wallet, url, directory: PACKAGE, deployment, checkAccessibility, watchErrors, capture, report });
  await wallet.context().close();
  server.close();
}

async function checkRelayedConnections(browser) {
  const built = spawnSync("bunx", ["vite", "build", "--logLevel", "warn", "--outDir", DIST_WITH_LOCAL_RELAY, "--emptyOutDir"], {
    cwd: PACKAGE,
    env: { ...process.env, WEB_WALLETCONNECT_RELAY: `ws://${RELAY_ADDRESS}` },
    encoding: "utf8",
  });
  assert.equal(built.status, 0, built.stderr);
  start("bun", ["dev/relay.ts"]);
  await reachable(`http://${RELAY_ADDRESS}`);
  const server = await serveDistribution(DIST_WITH_LOCAL_RELAY);
  const wallet = await productionPage(browser, `http://127.0.0.1:${server.address().port}/`, { hasApps: true });
  await flows.createWallet(wallet);
  const capture = (page, name) => page.screenshot({ path: join(SCREENSHOTS, `${name}.png`), fullPage: true });
  await checkWalletConnect({ context: wallet.context(), wallet, deployment, checkAccessibility, watchErrors, capture, report });
  await wallet.context().close();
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

async function checkPendingFaucet(browser, url) {
  const page = await productionPage(browser, url);
  const inners = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && new URL(request.url()).port === "8703") inners.push(JSON.parse(request.postData()).inner);
  });
  await flows.createWallet(page);
  await setOutage("faucetAnswer", true);
  await page.getByRole("button", { name: "Get 100 test XLM" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.locator('.steps li[data-state="now"]', { hasText: "The faucet signs" }).waitFor();
  await page.reload();
  await flows.unlock(page);
  await page.getByText("You asked for 100 XLM.").waitFor();
  assert.equal(await page.getByRole("button", { name: "Get 100 test XLM" }).count(), 0);
  await checkAccessibility(page, "pending faucet request");
  await page.getByRole("button", { name: "Ask again" }).click();
  await dialog.getByText("The faucet has not confirmed the deposit.").waitFor({ timeout: 30_000 });
  await setOutage("faucetAnswer", false);
  await dialog.getByRole("button", { name: "Try again" }).click();
  await dialog.getByRole("heading", { name: "Received 100 XLM" }).waitFor({ timeout: 30_000 });
  await dialog.getByRole("button", { name: "Done" }).click();
  assert.equal(await flows.balance(page, "XLM"), 100);
  assert.ok(inners.length > 2 && new Set(inners).size === 1, "a repeated faucet request used another inner");
  await flows.pick(page, "Deposit");
  await page.getByRole("button", { name: "Get 100 test XLM" }).waitFor();
  report("a faucet request survives a reload and a silent faucet, and repeats the same deposit");
}

async function checkFaucet(browser) {
  const server = await serveDistribution();
  const url = `http://127.0.0.1:${server.address().port}/`;
  const page = await productionPage(browser, url);
  await flows.createWallet(page);
  await page.getByText("Public: the faucet's account").waitFor();
  assert.ok(await page.getByRole("button", { name: "Review", exact: true }).evaluate((button) => button.classList.contains("secondary")));
  await checkAccessibility(page, "empty wallet");
  await flows.useFaucet(page);
  assert.equal(await flows.balance(page, "XLM"), 100);
  assert.equal(await page.locator(".faucet").count(), 0);
  await flows.quoteSwap(page, "25");
  await flows.finish(await flows.review(page), "Prove and swap", /^You bought/);
  assert.equal(await flows.balance(page, "XLM"), 75);
  report("a new wallet gets 100 XLM from the faucet with one click and swaps from it");

  await flows.pick(page, "Deposit");
  await setOutage("faucetLimit", true);
  const button = page.getByRole("button", { name: "Get 100 test XLM" });
  await button.click();
  await page.getByText("The faucet has reached its limit for now.").waitFor();
  assert.equal(await flows.balance(page, "XLM"), 75);
  await setOutage("faucetLimit", false);
  await page.getByRole("dialog").getByRole("button", { name: "Try again" }).click();
  await page.getByRole("dialog").getByRole("heading", { name: "Received 100 XLM" }).waitFor();
  await page.getByRole("button", { name: "Done" }).click();
  assert.equal(await flows.balance(page, "XLM"), 175);
  await flows.pick(page, "Deposit");
  await button.waitFor();
  await setOutage("faucet", true);
  await button.click();
  await page.getByText("The faucet is not available right now.").waitFor();
  await setOutage("faucet", false);
  await page.getByRole("button", { name: "Close" }).click();
  report("the faucet's limit and outage are explained, and a second deposit works");

  await checkPendingFaucet(browser, url);

  const alone = await productionPage(browser, url, { hasFaucet: false });
  await flows.createWallet(alone);
  await alone.getByText("The faucet is not running or cannot be reached.").waitFor();
  await alone.getByRole("button", { name: /^Connect/ }).waitFor();
  server.close();
  const built = spawnSync("bunx", ["vite", "build", "--logLevel", "warn", "--outDir", DIST_WITHOUT_FAUCET, "--emptyOutDir"], {
    cwd: PACKAGE,
    env: { ...process.env, WEB_FAUCET_URL: "" },
    encoding: "utf8",
  });
  assert.equal(built.status, 0, built.stderr);
  assert.doesNotMatch(readFileSync(join(DIST_WITHOUT_FAUCET, "index.html"), "utf8"), /8703/);
  const hidden = await serveDistribution(DIST_WITHOUT_FAUCET);
  const without = await productionPage(browser, `http://127.0.0.1:${hidden.address().port}/`);
  await flows.createWallet(without);
  await without.getByRole("button", { name: /^Connect/ }).waitFor();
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
  await page.getByRole("button", { name: "Get 100 test XLM" }).waitFor();
  await captureAll(page, "empty");
  await flows.useFaucet(page);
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
  await flows.moveAccount(page, await flows.newAccount(page), "Fund", "10");
  await captureAll(page, "accounts");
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
  await Promise.all([FIXTURE_URL, DEVELOPMENT_URL, `http://${RELAY_ADDRESS}`].map(assertFree));
  start("bun", ["dev/server.ts"]);
  await reachable(`${FIXTURE_URL}/v1/status`);
  browser = await chromium.launch({ channel: "chrome", headless: true });
  await checkConnections(browser);
  await checkRelayedConnections(browser);
  if (!process.argv.includes(CONNECT_FLAG)) {
    await checkProduction(browser);
    await checkFaucet(browser);
    await checkFixtureMode(browser);
  }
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
