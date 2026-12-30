import assert from "node:assert/strict";

export const PASSPHRASE = "correct horse battery";
const SETTLE_TIMEOUT = 30_000;
const REVIEW_BUTTON = /^Review( swap| private payment| public payment)?$/;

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

export const heading = (page, name) => page.getByRole("heading", { level: 1, name, exact: true }).waitFor();

export async function pick(page, name) {
  const menu = page.getByRole("button", { name: "Menu", exact: true });
  if (await menu.isVisible()) await menu.click();
  await page.getByRole("navigation", { name: "Pages" }).getByRole("link", { name, exact: true }).click();
  await heading(page, name);
}

export async function overview(page) {
  await page.evaluate(() => {
    if (location.hash !== "" && location.hash !== "#overview") location.hash = "#overview";
  });
  await heading(page, "Overview");
  return page.locator(".assets");
}

export const amount = (page, value) => page.locator("[data-amount]").fill(value);

export async function balance(page, code) {
  const assets = await overview(page);
  return Number((await assets.locator(`[data-balance="${code}"]`).textContent()).replaceAll(" ", ""));
}

export async function chooseAsset(page, code) {
  const choice = page.getByRole("radio", { name: new RegExp(`^${code}\\b`) });
  if (!(await choice.isVisible())) await page.getByRole("button", { name: "Back", exact: true }).click();
  await choice.check();
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.locator(".amount-card").waitFor();
}

export const recipient = (page) => page.locator(".address-input");

export async function transfer(page, { asset = "XLM", value, address, memo }) {
  await pick(page, "Send");
  await chooseAsset(page, asset);
  await recipient(page).fill(address);
  if (memo !== undefined) await page.getByLabel("Memo, only the recipient can read it").fill(memo);
  await amount(page, value);
}

export async function payOut(page, { asset = "XLM", value, payee }) {
  await pick(page, "Unshield");
  await chooseAsset(page, asset);
  await page.getByLabel("To Stellar account").fill(payee);
  await amount(page, value);
}

export const reviewButton = (page) => page.getByRole("button", { name: REVIEW_BUTTON });

export async function review(page) {
  await reviewButton(page).click();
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

export async function publicSource(page) {
  await pick(page, "Shield");
  await page.getByRole("button", { name: /^Public\b/ }).click();
  await page.locator(".account").waitFor();
}

export const varialButton = (page) => page.locator(".account").getByRole("button", { name: "Use a Varial account", exact: true });
const builtInButton = (page) => page.locator(".account").getByRole("button", { name: "Use the account in this wallet", exact: true });
const sourceNamed = (page, name) => page.locator(".account-row").getByText(name, { exact: true }).waitFor();

export async function useVarial(page) {
  if (await varialButton(page).isVisible()) await varialButton(page).click();
  await sourceNamed(page, "From Varial");
}

export async function useBuiltIn(page) {
  if (await builtInButton(page).isVisible()) await builtInButton(page).click();
  await sourceNamed(page, "In this wallet");
}

export async function fillDeposit(page, value) {
  await publicSource(page);
  await useVarial(page);
  await chooseAsset(page, "XLM");
  await amount(page, value);
}

export async function deposit(page, value) {
  await fillDeposit(page, value);
  return finish(await review(page), /^Sign in/, /^Deposited/);
}

export const faucetButton = (page) => page.getByRole("button", { name: "Get 100 test XLM" });

export async function useFaucet(page) {
  await faucetButton(page).click();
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

export const accountCards = (page) => page.locator("[data-account]");

export async function accounts(page) {
  await pick(page, "Accounts");
  await page.locator(".account-section").waitFor();
  return accountCards(page);
}

export async function openAccount(page, address) {
  const shown = page.locator(".account-details code", { hasText: address });
  if (await shown.isVisible()) return;
  const card = (await accounts(page)).and(page.locator(`[data-account="${address}"]`));
  await card.waitFor({ state: "attached" });
  if (!(await card.isVisible())) await page.locator(".account-empty summary").click();
  await card.click();
  await shown.waitFor();
}

export async function newAccount(page) {
  await accounts(page);
  await page.locator(".account-new").click();
  await page.getByRole("button", { name: "Create account", exact: true }).click();
  const address = (await page.locator(".account-details code").textContent()).trim();
  await accounts(page);
  await page.locator(`[data-account="${address}"]`).waitFor({ state: "attached" });
  return address;
}

export async function moveAccount(page, address, action, value) {
  await openAccount(page, address);
  await page.locator(".account-details").getByRole("button", { name: action, exact: true }).click();
  if (value) await amount(page, value);
  else await page.getByRole("button", { name: "MAX", exact: true }).click();
}

export async function accountHolds(page, address, text) {
  await openAccount(page, address);
  await page.locator(".account-strip .account-balance", { hasText: text }).waitFor({ timeout: SETTLE_TIMEOUT });
}

export async function publicAddress(page) {
  await pick(page, "Receive");
  await page.getByRole("button", { name: "Public", exact: true }).click();
  return (await page.locator(".receive-address").textContent()).trim();
}
