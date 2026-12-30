import assert from "node:assert/strict";
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "playwright-core";
import * as flows from "./flows.mjs";

const ROOT = new URL("../../..", import.meta.url).pathname;
const SCREENSHOTS = join(ROOT, process.env.WEB_LIVE_SCREENSHOTS ?? "target/live-screenshots");
const HORIZON = "https://horizon-testnet.stellar.org";
const VIEWPORT = { width: 1280, height: 1080 };
const LAND_TIMEOUT = 120_000;
const LOOKUP_ATTEMPTS = 20;
const LOOKUP_PAUSE = 1_500;
const SEED_PATTERN = /pqseed1[a-z0-9]+/g;
const MEMO = "lunch";
const RESTORED = /This wallet was restored/;
const RESTORE_ATTEMPTS = 40;
const RESTORE_PAUSE = 30_000;

const url = process.env.WEB_LIVE_URL ?? "http://127.0.0.1:4173/";
const seedFile = process.env.WEB_LIVE_SEED_FILE;
const payee = process.env.WEB_LIVE_PAYEE;
const swapAmount = process.env.WEB_LIVE_SWAP ?? "5";
const sendAmount = process.env.WEB_LIVE_SEND ?? "2";
const withdrawAmount = process.env.WEB_LIVE_WITHDRAW ?? "3";
const fundAmount = process.env.WEB_LIVE_FUND ?? "20";
const unshieldAmount = process.env.WEB_LIVE_UNSHIELD ?? "8";
const PUBLIC_DEPOSIT = "2";
const BALANCE_TOLERANCE = 0.001;
const deployment = JSON.parse(readFileSync(join(ROOT, "deployments/testnet.json"), "utf8"));

const seconds = (start) => `${((performance.now() - start) / 1_000).toFixed(1)} s`;
const capture = async (page, name) =>
  page.screenshot({ path: join(SCREENSHOTS, `${name}.png`), fullPage: !(await page.getByRole("dialog").isVisible()) });

async function openPage(browser) {
  const context = await browser.newContext({ viewport: VIEWPORT, acceptDownloads: true });
  const page = await context.newPage();
  page.on("pageerror", (error) => console.error(`page error: ${error}`));
  page.on("console", (message) => message.type() === "error" && console.error(`console: ${message.text()}`));
  await page.goto(url);
  return page;
}

async function onChain(hash) {
  for (let attempt = 0; attempt < LOOKUP_ATTEMPTS; attempt += 1) {
    const [horizon, rpc] = await Promise.all([
      fetch(`${HORIZON}/transactions/${hash}`).then((response) => (response.ok ? response.json() : undefined)),
      fetch(deployment.rpc_url, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getTransaction", params: { hash } }),
      }).then((response) => response.json()),
    ]);
    if (horizon && rpc.result?.status !== "NOT_FOUND") {
      assert.equal(horizon.successful, true, `${hash} failed according to Horizon`);
      assert.equal(rpc.result.status, "SUCCESS", `${hash} failed according to Stellar RPC`);
      return horizon;
    }
    await new Promise((resolve) => setTimeout(resolve, LOOKUP_PAUSE));
  }
  throw new Error(`${hash} was not found on Horizon and Stellar RPC`);
}

const receiptHash = async (dialog) => /\/tx\/([0-9a-f]{64})/.exec(await dialog.locator('.review-side a[href*="/tx/"]').getAttribute("href"))[1];

async function spend(page, name, action, outcome) {
  const planned = performance.now();
  const dialog = await flows.review(page);
  const button = dialog.getByRole("button", { name: action });
  await button.waitFor({ timeout: LAND_TIMEOUT });
  const reviewed = seconds(planned);
  await capture(page, `${name}-review`);
  const start = performance.now();
  await button.click();
  await dialog.locator('.steps li[data-state="now"]', { hasText: "Submitted" }).waitFor({ timeout: LAND_TIMEOUT });
  const submitted = seconds(start);
  await capture(page, `${name}-submitted`);
  await dialog.getByRole("heading", { name: outcome }).waitFor({ timeout: LAND_TIMEOUT });
  const confirmed = seconds(start);
  await capture(page, `${name}-confirmed`);
  const text = await dialog.innerText();
  const hash = await receiptHash(dialog);
  const proof = /[\d.]+ kB, made here in \d+ ms/.exec(text)?.[0] ?? "not needed";
  const record = await onChain(hash);
  console.log(`ok ${name} ${hash}`);
  console.log(`   ledger ${record.ledger}, proof ${proof}, review ready after ${reviewed}, submitted after ${submitted}, confirmed after ${confirmed}`);
  await dialog.getByRole("button", { name: "Done" }).click();
  await dialog.waitFor({ state: "detached" });
  return start;
}

async function waitUntilSpendable(page) {
  for (let attempt = 0; attempt < RESTORE_ATTEMPTS; attempt += 1) {
    await flows.quoteSwap(page, swapAmount);
    await flows.reviewButton(page).click();
    const dialog = page.getByRole("dialog");
    const answer = await dialog.getByRole("button", { name: "Prove and swap" }).or(dialog.getByText(RESTORED)).innerText({ timeout: LAND_TIMEOUT });
    await dialog.getByRole("button", { name: "Close" }).click();
    if (!RESTORED.test(answer)) return;
    await new Promise((resolve) => setTimeout(resolve, RESTORE_PAUSE));
  }
  throw new Error("the restored wallet still may not spend");
}

async function fundFromFaucet(page) {
  const button = flows.faucetButton(page);
  await button.waitFor();
  await capture(page, "faucet-empty-wallet");
  const start = performance.now();
  await button.click();
  const dialog = page.getByRole("dialog");
  await dialog.locator('.steps li[data-state="now"]', { hasText: "Submitted" }).waitFor({ timeout: LAND_TIMEOUT });
  const submitted = seconds(start);
  await capture(page, "faucet-submitted");
  await dialog.getByRole("heading", { name: "Received 100 XLM" }).waitFor({ timeout: LAND_TIMEOUT });
  const confirmed = seconds(start);
  await capture(page, "faucet-confirmed");
  const hash = await receiptHash(dialog);
  const record = await onChain(hash);
  console.log(`ok faucet ${hash}`);
  console.log(`   ledger ${record.ledger}, paid by ${record.source_account}, submitted after ${submitted}, funds confirmed after ${confirmed}`);
  await dialog.getByRole("button", { name: "Done" }).click();
  await dialog.waitFor({ state: "detached" });
  assert.equal(await flows.balance(page, "XLM"), 100);
}

async function useAccount(page) {
  const account = await flows.newAccount(page);
  await flows.accountHolds(page, account, "Not funded yet");
  const missing = await fetch(`${HORIZON}/accounts/${account}`);
  assert.equal(missing.status, 404, "the new account already exists");
  await flows.moveAccount(page, account, "Fund", fundAmount);
  await spend(page, "fund-account", "Prove and fund", /^Funded/);
  await flows.accountHolds(page, account, "XLM");
  await capture(page, "account-funded");
  const before = await flows.balance(page, "XLM");
  await flows.moveAccount(page, account, "Shield back");
  await spend(page, "shield-back", "Shield back", /^Shielded/);
  const shielded = (await flows.balance(page, "XLM")) - before;
  assert.ok(shielded > 0, "shielding back added nothing");
  const left = await fetch(`${HORIZON}/accounts/${account}`).then((response) => response.json());
  console.log(`ok account ${account} was created by the pool, shielded ${shielded.toFixed(4)} XLM back and keeps ${left.balances[0].balance} XLM`);
  await capture(page, "account-shielded");
}

async function usePublicAccount(page) {
  const address = await flows.publicAddress(page);
  await flows.payOut(page, { value: unshieldAmount, payee: address });
  await spend(page, "unshield-to-public-account", "Prove and withdraw", /^Withdrawn/);
  const before = await flows.balance(page, "XLM");
  await flows.publicSource(page);
  await flows.useBuiltIn(page);
  await flows.chooseAsset(page, "XLM");
  await flows.amount(page, PUBLIC_DEPOSIT);
  await spend(page, "shield-from-public-account", "Sign and shield", /^Deposited/);
  const shielded = (await flows.balance(page, "XLM")) - before;
  assert.ok(Math.abs(shielded - Number(PUBLIC_DEPOSIT)) < BALANCE_TOLERANCE, "the deposit from the public account added another amount");
  console.log(`ok public account ${address} shielded ${PUBLIC_DEPOSIT} XLM with its own key`);
  await capture(page, "public-account-shielded");
}

async function run(browser) {
  const opened = performance.now();
  const alice = await openPage(browser);
  if (seedFile) {
    await flows.restoreWallet(alice, readFileSync(seedFile, "utf8").trim());
  } else {
    await flows.createWallet(alice);
    await fundFromFaucet(alice);
  }
  await alice.locator(".assets").waitFor();
  const before = { XLM: await flows.balance(alice, "XLM"), TUSDC: await flows.balance(alice, "TUSDC") };
  console.log(`ok wallet ready after ${seconds(opened)}: ${before.XLM} XLM, ${before.TUSDC} TUSDC`);
  await capture(alice, "wallet");
  if (seedFile) await waitUntilSpendable(alice);

  await flows.quoteSwap(alice, swapAmount);
  await capture(alice, "swap-form");
  await spend(alice, "swap", "Prove and swap", /^You bought/);
  const bought = (await flows.balance(alice, "TUSDC")) - before.TUSDC;
  assert.ok(bought > 0, "the swap added no TUSDC");
  await capture(alice, "wallet-after-swap");

  const bob = await openPage(browser);
  await flows.createWallet(bob);
  await flows.pick(bob, "Receive");
  const [download] = await Promise.all([bob.waitForEvent("download"), bob.getByRole("button", { name: "Save as file" }).click()]);
  const address = readFileSync(await download.path(), "utf8");
  await flows.transfer(alice, { value: sendAmount, address, memo: MEMO });
  await alice.locator(".identity").waitFor();
  const start = await spend(alice, "transfer", "Prove and send", /^Sent/);
  await flows.pick(bob, "Activity");
  await bob.getByText(`Received ${sendAmount} XLM`).waitFor({ timeout: LAND_TIMEOUT });
  await bob.getByText(`Memo: ${MEMO}`).waitFor();
  assert.equal(await flows.balance(bob, "XLM"), Number(sendAmount));
  console.log(`ok the second wallet shows ${sendAmount} XLM ${seconds(start)} after the sender clicked`);
  await capture(bob, "transfer-received");

  await useAccount(alice);
  await usePublicAccount(alice);

  if (!payee) return console.log("ok no WEB_LIVE_PAYEE, so nothing is withdrawn");
  await flows.payOut(alice, { value: withdrawAmount, payee });
  await spend(alice, "withdraw", "Prove and withdraw", /^Withdrawn/);
  await capture(alice, "wallet-after-withdraw");
  await flows.pick(alice, "Activity");
  await alice.getByRole("radio", { name: "What everyone sees" }).check();
  await capture(alice, "public-record");
  console.log(`ok final balance ${await flows.balance(alice, "XLM")} XLM, ${await flows.balance(alice, "TUSDC")} TUSDC, screenshots in ${SCREENSHOTS}`);
}

mkdirSync(SCREENSHOTS, { recursive: true });
const browser = await chromium.launch({ channel: "chrome", headless: true });
try {
  await run(browser);
} catch (error) {
  const pages = browser.contexts().flatMap((context) => context.pages());
  for (const [index, page] of pages.entries()) {
    if (await page.locator(".shell").isVisible()) await capture(page, `failure-${index}`);
  }
  console.error(String(error?.stack ?? error).replace(SEED_PATTERN, "[seed]"));
  process.exitCode = 1;
} finally {
  await browser.close();
}
