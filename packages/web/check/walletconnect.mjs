import assert from "node:assert/strict";
import { SignClient } from "@walletconnect/sign-client";
import { Account, Asset, Keypair, Operation, TransactionBuilder, xdr } from "@stellar/stellar-sdk";
import * as flows from "./flows.mjs";

const RELAY = "ws://127.0.0.1:8798";
const CHAIN = "stellar:testnet";
const OTHER_CHAIN = "stellar:pubnet";
const SIGN = "stellar_signXDR";
const WALLETS_KIT_METHODS = [SIGN, "stellar_signAndSubmitXDR", "stellar_signAuthEntry", "stellar_signMessage"];
const PROJECT = "9270e0a0c9a384a30c40c5b404b50f89";
const REJECTED = 5000;
const SHORT_EXPIRY = 300;
const FEE = "10000";
const GUARD_MARGIN = 100;
const SETTLE_PAUSE = 1_000;
const FUNDING = "20";
const APP_ORIGIN = "https://lending.example";
const KEY_URL = "https://verify.walletconnect.org/v3/public-key";
const TOKEN_SECONDS = 600;
const SIGNING = { name: "ECDSA", namedCurve: "P-256", hash: "SHA-256" };

function memory() {
  const entries = new Map();
  return {
    getKeys: async () => [...entries.keys()],
    getEntries: async () => [...entries],
    getItem: async (key) => entries.get(key),
    setItem: async (key, value) => void entries.set(key, value),
    removeItem: async (key) => void entries.delete(key),
  };
}

const newApp = () =>
  SignClient.init({
    projectId: PROJECT,
    relayUrl: RELAY,
    telemetryEnabled: false,
    logger: "silent",
    storage: memory(),
    customStoragePrefix: "check-app",
    metadata: { name: "Lending app\u202e", description: "check", url: APP_ORIGIN, icons: [] },
  });

const outcome = (promise) =>
  promise.then(
    (value) => ({ value }),
    (error) => ({ code: error.code, message: error.message }),
  );

async function propose(app, page, { chain = CHAIN, methods = WALLETS_KIT_METHODS } = {}) {
  const { uri, approval } = await app.connect({ optionalNamespaces: { stellar: { methods, chains: [chain], events: [] } } });
  const answer = outcome(approval());
  await page.getByLabel("WalletConnect link").fill(`  ${uri}\n`);
  await page.getByRole("button", { name: "Continue" }).click();
  return answer;
}

async function press(page, name) {
  await page.locator(".connect-decision .primary").waitFor();
  await page.locator(".connect-end").evaluateAll(([end]) => end?.scrollIntoView({ block: "center" }));
  const button = page.getByRole("button", { name, exact: true });
  await button.waitFor();
  await page.waitForTimeout(GUARD_MARGIN);
  await button.click();
}

const heading = (page, name) => page.getByRole("heading", { level: 2, name, exact: true }).waitFor();
const requester = (page) => page.getByRole("group", { name: "Requesting site" });
const decision = (page) => page.getByRole("button", { name: /^(Approve|Scroll to the end)$/ });
const logged = (page, event) => page.locator(".connect-history li").filter({ has: page.locator("strong", { hasText: new RegExp(`^${event}$`) }) });
const relayWorker = (page) => page.workers().findLast((worker) => worker.url().startsWith("data:"));

async function chooseExisting(page, account) {
  await page.getByRole("button", { name: /^An account you have/ }).click();
  await page.locator(`[data-account="${account}"]`).click();
}

async function checkIsolation(page) {
  const worker = relayWorker(page);
  assert.ok(worker, "WalletConnect must run in a worker of its own");
  const found = await worker.evaluate(async () => ({
    globals: ["document", "window", "localStorage", "sessionStorage"].filter((name) => typeof globalThis[name] !== "undefined"),
    origin: globalThis.origin,
    vault: await new Promise((resolve) => {
      try {
        const opening = indexedDB.open("wallet");
        opening.onsuccess = () => resolve("opened");
        opening.onerror = () => resolve(opening.error.name);
      } catch (error) {
        resolve(error.name);
      }
    }),
  }));
  assert.deepEqual(found, { globals: [], origin: "null", vault: "SecurityError" });
}

const encoded = (value) => Buffer.from(value).toString("base64url");

async function attester(context) {
  const { publicKey, privateKey } = await crypto.subtle.generateKey(SIGNING, true, ["sign", "verify"]);
  const key = await crypto.subtle.exportKey("jwk", publicKey);
  await context.route(KEY_URL, (route) => route.fulfill({ json: { publicKey: key }, headers: { "access-control-allow-origin": "*" } }));
  return async (id, { origin = APP_ORIGIN, isScam = false, messageId = id, isForged = false }) => {
    const exp = Math.floor(Date.now() / 1_000) + TOKEN_SECONDS;
    const content = `${encoded('{"alg":"ES256","typ":"JWT"}')}.${encoded(JSON.stringify({ id: messageId, origin, isScam, isVerified: true, exp }))}`;
    const signature = new Uint8Array(await crypto.subtle.sign(SIGNING, privateKey, new TextEncoder().encode(content)));
    if (isForged) signature[0] ^= 1;
    return `${content}.${encoded(signature)}`;
  };
}

async function checkAttestations({ context, app, page }) {
  const attest = await attester(context);
  const { register } = app.core.verify;
  for (const [claims, trust, text] of [
    [{}, "verified", "WalletConnect signed that this link came from this address."],
    [{ isForged: true }, "unverified", "WalletConnect could not confirm this."],
    [{ messageId: "another" }, "unverified", "WalletConnect could not confirm this."],
    [{ origin: "https://fake.example" }, "mismatch", "This app can be a fake."],
    [{ isScam: true }, "scam", "You can only decline."],
  ]) {
    app.core.verify.register = ({ id }) => attest(id, claims);
    const answer = propose(app, page);
    await heading(page, "Choose an account");
    assert.equal(await requester(page).getAttribute("data-trust"), trust);
    await requester(page).getByText(text).waitFor();
    await page.getByRole("button", { name: "Decline" }).click();
    assert.equal((await answer).code, REJECTED);
  }
  app.core.verify.register = register;
}

async function leaveBeforeTheAnswer(page) {
  await page.evaluate(() => {
    const watching = new MutationObserver(() => {
      const button = [...document.querySelectorAll(".connect-app button")].find(({ textContent }) => textContent === "Disconnect");
      if (!button || !document.querySelector(".connect-app [role=status]")) return;
      watching.disconnect();
      globalThis.leftEarly = true;
      button.click();
    });
    watching.observe(document.body, { childList: true, subtree: true });
  });
  await press(page, "Connect");
  await page.getByText("The app may already know this account.").first().waitFor();
  assert.ok(await page.evaluate(() => globalThis.leftEarly));
  assert.equal(await logged(page, "Connected").count(), 0);
}

async function checkEarlyDisconnect({ app, page, checkAccessibility, capture }) {
  const first = propose(app, page);
  await heading(page, "Choose an account");
  await flows.amount(page, FUNDING);
  await page.getByText("this account was funded from the pool").waitFor();
  await press(page, "Create and fund");
  await flows.finish(page.getByRole("dialog"), "Prove and fund", /^Funded/);
  await page.getByText("is funded.").waitFor();
  const account = (await page.locator(".connect-request > code").textContent()).trim();
  const key = xdr.LedgerKey.account(new xdr.LedgerKeyAccount({ accountId: Keypair.fromPublicKey(account).xdrPublicKey() })).toXdr("base64");
  const lookups = [];
  page.on("request", (request) => request.postData()?.includes(key) && lookups.push(request.url()));
  await leaveBeforeTheAnswer(page);
  await page.waitForTimeout(SETTLE_PAUSE);
  assert.deepEqual(lookups, [], "the balance was read without a question");
  await checkAccessibility(page, "walletconnect parted");
  await capture(page, "walletconnect-parted");
  await page.getByRole("button", { name: "Check what can go back" }).click();
  await page.getByRole("button", { name: "Shield back" }).waitFor();
  assert.ok(lookups.length > 0);
  await Promise.race([first, page.waitForTimeout(SETTLE_PAUSE)]);

  const second = propose(app, page);
  await heading(page, "Choose an account");
  await page.getByRole("button", { name: "Create and fund", exact: true }).waitFor();
  assert.equal(await page.locator(".connect-request").getByText(account).count(), 0, "a shared account was offered as new");
  await page.getByRole("button", { name: /^An account you have/ }).click();
  await page.locator(`[data-account="${account}"]`).getByText(`Used in this session with ${APP_ORIGIN}`).waitFor();
  await page.getByRole("button", { name: "Decline" }).click();
  assert.equal((await second).code, REJECTED);
}

export async function checkWalletConnect({ context, wallet: page, deployment, checkAccessibility, capture, report }) {
  const network = deployment.network_passphrase;
  await flows.useFaucet(page);
  const account = await flows.newAccount(page);
  await flows.pick(page, "Connect");
  assert.equal(await page.evaluate(() => window.opener), null);
  assert.equal(relayWorker(page), undefined, "WalletConnect starts before it is used");
  await checkAccessibility(page, "walletconnect link");
  await page.getByLabel("WalletConnect link").fill("https://lending.example");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("alert").waitFor();

  const app = await newApp();
  assert.ok((await propose(app, page, { chain: OTHER_CHAIN })).code, "another network must be refused");
  await page.getByRole("alert").waitFor();
  assert.ok((await propose(app, page, { methods: ["stellar_signAndSubmitXDR"] })).code, "submitting alone must be refused");
  await page.getByRole("alert").waitFor();
  report("a wrong link, another network and an unsupported method are refused with a reason");

  const linking = propose(app, page);
  await heading(page, "Choose an account");
  assert.equal(await requester(page).getAttribute("data-trust"), "unverified");
  assert.match(await requester(page).innerText(), /^Connect request\s+Says it is Lending app, https:\/\/lending\.example\./);
  await checkIsolation(page);
  report("the WalletConnect worker has no page, and the browser refuses it the vault");
  await chooseExisting(page, account);
  await checkAccessibility(page, "walletconnect account");
  await capture(page, "walletconnect-account");
  await press(page, "Connect");
  const { value: session } = await linking;
  assert.deepEqual(session.namespaces.stellar.accounts, [`${CHAIN}:${account}`]);
  assert.deepEqual([...session.namespaces.stellar.methods].sort(), ["stellar_signAuthEntry", SIGN]);
  await logged(page, "Connected").waitFor();
  report("an app linked through WalletConnect learns one account and is shown as unconfirmed");

  const payment = new TransactionBuilder(new Account(account, "7"), { fee: FEE, networkPassphrase: network })
    .addOperation(Operation.payment({ destination: Keypair.random().publicKey(), asset: Asset.native(), amount: "3" }))
    .setTimeout(0)
    .build();
  const request = (method = SIGN, chainId = CHAIN, { topic } = session) =>
    outcome(app.request({ topic, chainId, expiry: SHORT_EXPIRY, request: { method, params: { xdr: payment.toXDR() } } }));

  const signing = request();
  await heading(page, "Sign a transaction");
  assert.ok((await request()).code, "a second request must be refused while one is open");
  await heading(page, "Sign a transaction");
  await capture(page, "walletconnect-transaction");
  await press(page, "Approve");
  const { value } = await signing;
  const signed = TransactionBuilder.fromXDR(value.signedXDR, network);
  assert.deepEqual(signed.hash(), payment.hash());
  assert.ok(Keypair.fromPublicKey(account).verify(signed.hash(), signed.signatures[0].signature.value));
  report("one request at a time is shown and signed for the linked account");

  const declining = request();
  await heading(page, "Sign a transaction");
  await press(page, "Decline");
  assert.equal((await declining).code, REJECTED);
  for (const refused of [await request("stellar_signMessage"), await request(SIGN, OTHER_CHAIN)]) {
    assert.equal(refused.value, undefined);
    assert.ok(refused.message);
  }
  assert.equal(await decision(page).count(), 0);
  report("declining reaches the app, and other methods and networks are refused");

  const stored = await page.evaluate(async () => JSON.stringify([Object.keys(localStorage), (await indexedDB.databases()).map(({ name }) => name)]));
  assert.doesNotMatch(stored, /wc@|walletconnect/i);

  const isEnded = new Promise((resolve) => app.once("session_delete", resolve));
  const pending = request();
  await heading(page, "Sign a transaction");
  await page.getByRole("button", { name: "Lock", exact: true }).click();
  await page.getByLabel("Password", { exact: true }).waitFor();
  await isEnded;
  assert.equal(await decision(page).count(), 0);
  await Promise.race([pending.then(({ value: late }) => assert.equal(late, undefined)), page.waitForTimeout(SETTLE_PAUSE)]);
  await flows.unlock(page);
  await page.getByText("No app is connected.").waitFor();
  assert.equal(await page.locator(".connect-history").count(), 0);
  report("locking ends the session during a request, and nothing about it is stored");

  const again = propose(app, page);
  await heading(page, "Choose an account");
  await page.getByRole("button", { name: "Decline" }).click();
  assert.equal((await again).code, REJECTED);
  report("a new link works after a lock, and declining it tells the app");

  await checkAttestations({ context, app, page });
  report("the page checks WalletConnect's signed statement itself, and warns about fakes and scams");

  await checkEarlyDisconnect({ app, page, checkAccessibility, capture });
  report("an account that an app may know is never offered as new, and its balance is read only on request");

  const leaving = propose(app, page);
  await heading(page, "Choose an account");
  await chooseExisting(page, account);
  await press(page, "Connect");
  const { value: last } = await leaving;
  await logged(page, "Connected").waitFor();
  const dropped = request(SIGN, CHAIN, last);
  await heading(page, "Sign a transaction");
  await page.getByRole("button", { name: "Disconnect", exact: true }).click();
  await logged(page, "Cancelled").getByText("You disconnected while a request was open. Nothing was shared or signed.").waitFor();
  assert.equal(await logged(page, "Ran out of time").count(), 0);
  await Promise.race([dropped.then(({ value: late }) => assert.equal(late, undefined)), page.waitForTimeout(SETTLE_PAUSE)]);
  report("disconnecting during a request is logged as that");

  const breaking = propose(app, page);
  await heading(page, "Choose an account");
  await chooseExisting(page, account);
  const worker = relayWorker(page);
  await press(page, "Connect");
  assert.ok((await breaking).value);
  await page.getByText("The next request of the app appears here by itself.").waitFor();
  await worker.evaluate(() => globalThis.postMessage({ kind: "closed" })).catch(() => undefined);
  await page.getByText("The connection to WalletConnect broke, so it was closed.").first().waitFor();
  await page.getByText("No app is connected.").waitFor();
  report("a worker that stops by itself ends the connection in view");
  app.core.heartbeat.stop();
  await app.core.relayer.transportClose();
}
