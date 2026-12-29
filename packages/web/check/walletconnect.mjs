import assert from "node:assert/strict";
import { SignClient } from "@walletconnect/sign-client";
import { Account, Asset, Keypair, Operation, TransactionBuilder } from "@stellar/stellar-sdk";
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
const TAB = { width: 1280, height: 900 };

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
    metadata: { name: "Lending app\u202e", description: "check", url: "https://lending.example", icons: [] },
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
  const button = page.getByRole("button", { name, exact: true });
  await button.waitFor();
  await page.waitForTimeout(GUARD_MARGIN);
  await button.click();
}

const heading = (page, name) => page.getByRole("heading", { level: 1, name }).waitFor();

export async function checkWalletConnect({ context, wallet, deployment, checkAccessibility, watchErrors, capture, report }) {
  const network = deployment.network_passphrase;
  const account = await flows.newAccount(wallet);
  const [page] = await Promise.all([context.waitForEvent("page"), wallet.getByRole("link", { name: /^Connect to an app/ }).click()]);
  watchErrors(page);
  await page.setViewportSize(TAB);
  await heading(page, "Connect to an app");
  assert.equal(await page.evaluate(() => window.opener), null);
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
  await heading(page, "Open your wallet");
  await page.getByLabel("Passphrase").fill(flows.PASSPHRASE);
  await page.getByRole("button", { name: "Open", exact: true }).click();
  const asker = page.getByRole("group", { name: "Requesting site" });
  assert.equal(await asker.getAttribute("data-trust"), "unverified");
  assert.match(await asker.innerText(), /^Connect request\s+Says it is Lending app, https:\/\/lending\.example\./);
  await page.locator(`[data-account="${account}"]`).click();
  await checkAccessibility(page, "walletconnect account");
  await capture(page, "walletconnect-account");
  await press(page, "Connect");
  const { value: session } = await linking;
  assert.deepEqual(session.namespaces.stellar.accounts, [`${CHAIN}:${account}`]);
  assert.deepEqual([...session.namespaces.stellar.methods].sort(), ["stellar_signAuthEntry", SIGN]);
  await heading(page, "Done");
  report("an app linked through WalletConnect learns one account and is shown as unconfirmed");

  const payment = new TransactionBuilder(new Account(account, "7"), { fee: FEE, networkPassphrase: network })
    .addOperation(Operation.payment({ destination: Keypair.random().publicKey(), asset: Asset.native(), amount: "3" }))
    .setTimeout(0)
    .build();
  const request = (method = SIGN, chainId = CHAIN) =>
    outcome(app.request({ topic: session.topic, chainId, expiry: SHORT_EXPIRY, request: { method, params: { xdr: payment.toXDR() } } }));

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
  assert.equal(await page.getByRole("button", { name: "Approve" }).count(), 0);
  report("declining reaches the app, and other methods and networks are refused");

  const stored = await page.evaluate(async () => JSON.stringify([Object.keys(localStorage), (await indexedDB.databases()).map(({ name }) => name)]));
  assert.doesNotMatch(stored, /wc@|walletconnect/i);

  const isEnded = new Promise((resolve) => app.once("session_delete", resolve));
  const pending = request();
  await heading(page, "Sign a transaction");
  await page.getByRole("button", { name: "Lock" }).click();
  await heading(page, "The app is disconnected");
  await isEnded;
  assert.equal(await page.getByRole("button", { name: "Approve" }).count(), 0);
  await Promise.race([pending.then(({ value: late }) => assert.equal(late, undefined)), page.waitForTimeout(SETTLE_PAUSE)]);
  report("locking ends the session during a request, and nothing about it is stored");

  const again = propose(app, page);
  await heading(page, "Open your wallet");
  await page.getByRole("button", { name: "Decline" }).click();
  assert.equal((await again).code, REJECTED);
  report("a new link works after a lock, and declining it tells the app");
  await page.close();
  app.core.heartbeat.stop();
  await app.core.relayer.transportClose();
}
