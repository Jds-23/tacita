import assert from "node:assert/strict";

export const PASSPHRASE = "correct horse battery";
const SETTLE_TIMEOUT = 30_000;

export async function createWallet(page) {
  await page.getByRole("button", { name: "Create a wallet" }).click();
  await page.locator(".seed").waitFor();
  const groups = await page.locator(".seed code").allTextContents();
  await page.getByRole("button", { name: "I have a backup" }).click();
  for (const label of await page.locator("form .row label").all()) {
    const position = Number(/Group (\d+)/.exec(await label.textContent())[1]) - 1;
    await label.locator("input").fill(groups[position]);
  }
  await page.getByRole("button", { name: "Check backup" }).click();
  await choosePassphrase(page, "Create wallet");
  return groups.join("");
}

async function choosePassphrase(page, action) {
  await page.getByLabel("Passphrase", { exact: true }).fill(PASSPHRASE);
  await page.getByLabel("Repeat passphrase").fill(PASSPHRASE);
  await page.getByRole("button", { name: action }).click();
  await synced(page);
}

export async function restoreWallet(page, seed) {
  await page.getByRole("button", { name: "Restore from a seed" }).click();
  await page.getByRole("textbox", { name: "Seed" }).fill(seed);
  await choosePassphrase(page, "Restore wallet");
}

export const synced = (page) => page.locator('.sync[data-state="current"]').waitFor({ timeout: SETTLE_TIMEOUT });

export async function unlock(page) {
  await page.getByLabel("Passphrase").fill(PASSPHRASE);
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await synced(page);
}

export const pick = (page, tab) => page.getByRole("navigation").getByRole("button", { name: tab, exact: true }).click();

export const amount = (page, value) => page.locator("#amount").fill(value);

export const balance = async (page, code) => Number((await page.locator(`[data-balance="${code}"]`).textContent()).replaceAll(" ", ""));

export async function review(page) {
  await page.getByRole("button", { name: "Review", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.locator(".window").waitFor();
  assert.match(await dialog.innerText(), /Everyone can see[\s\S]*Stays hidden/);
  return dialog;
}

export async function finish(dialog, action, outcome) {
  await dialog.getByRole("button", { name: action }).click();
  await dialog.getByRole("heading", { name: outcome }).waitFor({ timeout: SETTLE_TIMEOUT });
  const text = await dialog.innerText();
  await dialog.getByRole("button", { name: "Done" }).click();
  await dialog.waitFor({ state: "detached" });
  return text;
}

export async function deposit(page, value) {
  await pick(page, "Deposit");
  await amount(page, value);
  const connect = page.getByRole("button", { name: /^Connect/ });
  if (await connect.isVisible()) await connect.click();
  await page.locator(".account-row").waitFor();
  return finish(await review(page), /^Sign in/, /^Deposited/);
}

export async function useFaucet(page) {
  await page.getByRole("button", { name: "Get 100 test XLM" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("heading", { name: "Received 100 XLM" }).waitFor({ timeout: SETTLE_TIMEOUT });
  assert.match(await dialog.innerText(), /Everyone can see[\s\S]*Paid by the faucet's account[\s\S]*100 XLM[\s\S]*Ledger \d+[\s\S]*\(inner\)[\s\S]*Stays hidden/);
  await dialog.getByRole("button", { name: "Done" }).click();
  await dialog.waitFor({ state: "detached" });
}

export async function quoteSwap(page, value) {
  await pick(page, "Swap");
  await amount(page, value);
  await page.locator(".quote-output").waitFor();
}

export const accountRow = (page, position = 0) => page.locator("[data-account]").nth(position);

export async function newAccount(page) {
  await pick(page, "Accounts");
  const known = await page.locator("[data-account]").count();
  await page.getByRole("button", { name: "New disposable account" }).click();
  await page.locator("[data-account]").nth(known).waitFor();
  return accountRow(page).getAttribute("data-account");
}

export async function moveAccount(page, address, action, value) {
  await pick(page, "Accounts");
  await page.locator(`[data-account="${address}"]`).getByRole("button", { name: action, exact: true }).click();
  if (value) await amount(page, value);
  else await page.getByRole("button", { name: /Use all$/ }).click();
}

export const accountHolds = (page, address, text) => page.locator(`[data-account="${address}"] .account-balance`, { hasText: text }).waitFor({ timeout: SETTLE_TIMEOUT });
