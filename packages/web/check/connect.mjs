import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { Account, Address, Asset, Contract, FeeBumpTransaction, Keypair, Memo, Operation, TransactionBuilder, authorizeEntry, nativeToScVal, xdr } from "@stellar/stellar-sdk";
import * as flows from "./flows.mjs";

const INVALID = -3;
const DECLINED = -4;
const FEE = "10000";
const VALID_LEDGERS = 1_000_000;
const OTHER_NETWORK = "Public Global Stellar Network ; September 2015";
const POPUP = { width: 420, height: 680 };
const TALL = { width: 420, height: 1600 };
const GUARD_MARGIN = 100;
const PAST_GUARD = 1_000;
const MANY_STEPS = 9;
const SEQUENCE = "7";
const EARLY_CLICKS = 5;
const EARLY_CLICK_PAUSE = 250;

function bundleKit(directory) {
  const built = spawnSync("bun", ["build", "../connect/src/index.ts", "--target", "browser", "--format", "esm"], { cwd: directory, encoding: "utf8" });
  assert.equal(built.status, 0, built.stderr);
  return built.stdout;
}

async function serveApp(kit) {
  const page = `<!doctype html><html lang="en"><title>App</title><link rel="icon" href="data:,"><h1>App</h1><script type="module">import * as kit from "/kit.js"; globalThis.kit = kit;</script></html>`;
  const server = createServer((request, response) => {
    const isKit = request.url === "/kit.js";
    response.writeHead(200, { "content-type": isKit ? "text/javascript" : "text/html" }).end(isKit ? kit : page);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { server, url: `http://127.0.0.1:${server.address().port}/` };
}

async function openApp(context, appUrl, walletUrl, watchErrors) {
  const app = await context.newPage();
  watchErrors(app);
  await app.goto(appUrl);
  await app.waitForFunction(() => globalThis.kit);
  await app.evaluate((url) => {
    globalThis.tacita = new globalThis.kit.TacitaConnect({ walletUrl: url });
  }, walletUrl);
  return app;
}

const ask = (app, method, ...parameters) =>
  app.evaluate(
    ([name, values]) =>
      globalThis.tacita[name](...values).then(
        (value) => ({ value }),
        ({ code, message }) => ({ code, message }),
      ),
    [method, parameters],
  );

function paymentFrom(source, network, operations, memo = Memo.none()) {
  const builder = new TransactionBuilder(new Account(source, SEQUENCE), { fee: FEE, networkPassphrase: network });
  for (const operation of operations) builder.addOperation(operation);
  return builder.addMemo(memo).setTimeout(0).build();
}

function unsignedEntry(contract, from, to) {
  const invocation = new xdr.SorobanAuthorizedInvocation({
    function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(
      new Contract(contract).call("transfer", new Address(from).toScVal(), new Address(to).toScVal(), nativeToScVal(20_000_000n, { type: "i128" })).body.invokeHostFunctionOp.hostFunction.invokeContract,
    ),
    subInvocations: [],
  });
  const credentials = new xdr.SorobanAddressCredentials({ address: new Address(from).toScAddress(), nonce: 5n, signatureExpirationLedger: 0, signature: xdr.ScVal.scvVoid() });
  return [xdr.SorobanCredentials.sorobanCredentialsAddress(credentials), xdr.SorobanCredentials.sorobanCredentialsAddressV2(credentials)].map(
    (kind) => new xdr.SorobanAuthorizationEntry({ credentials: kind, rootInvocation: invocation }),
  );
}

const action = (popup) => popup.locator(".connect-decision .primary");

async function approve(popup, name = "Approve") {
  await action(popup).waitFor();
  await popup.keyboard.press("End");
  const button = popup.getByRole("button", { name, exact: true });
  await button.waitFor();
  await popup.waitForTimeout(GUARD_MARGIN);
  await button.click();
}

async function checkReading({ app, popup, account, network, deployment }) {
  const { code, issuer } = deployment.assets.find((listed) => listed.issuer);
  const hop = new Asset(code, issuer);
  const operations = Array.from({ length: MANY_STEPS - 1 }, () => Operation.payment({ destination: Keypair.random().publicKey(), asset: Asset.native(), amount: "1" }));
  operations.push(Operation.pathPaymentStrictSend({ sendAsset: Asset.native(), sendAmount: "1", destination: account, destAsset: Asset.native(), destMin: "0.5", path: [hop] }));
  const long = paymentFrom(account, network, operations, Memo.text("order 77"));

  const byKeyboard = ask(app, "signTransaction", long.toXDR());
  await popup.getByRole("heading", { name: "Sign a transaction" }).waitFor();
  await popup.locator(".connect-steps").waitFor();
  await popup.waitForTimeout(PAST_GUARD);
  assert.equal(await action(popup).textContent(), "Scroll to the end");
  assert.ok(await action(popup).isDisabled(), "a long request must be read to its end");
  const memo = await popup.getByText('"order 77"').boundingBox();
  const steps = await popup.locator(".connect-steps").boundingBox();
  assert.ok(memo.y + memo.height <= steps.y, "the memo must be above the steps");
  await popup.getByText("Sequence number", { exact: true }).waitFor();
  assert.ok(await popup.locator(`[data-step="${MANY_STEPS}"]`).getByText("Converted through").isVisible());
  await popup.mouse.move(200, 200);
  await popup.mouse.wheel(0, 200);
  await popup.waitForTimeout(PAST_GUARD);
  assert.ok(await action(popup).isDisabled(), "a part of the request is not all of it");
  await popup.keyboard.press("End");
  await popup.waitForFunction(() => document.querySelector(".connect-decision .primary").textContent === "Approve");
  assert.ok(await action(popup).isDisabled(), "the pause starts again at the end");
  await approve(popup);
  assert.ok((await byKeyboard).value);

  const bySkipping = ask(app, "signTransaction", long.toXDR());
  const skip = popup.getByRole("button", { name: "Go to the end of the request" });
  await skip.focus();
  await skip.press("Enter");
  await popup.getByRole("button", { name: "Approve", exact: true }).waitFor();
  assert.equal(await popup.evaluate(() => document.activeElement.textContent), "End of the request");
  await popup.getByRole("button", { name: "Decline" }).click();
  assert.equal((await bySkipping).code, DECLINED);

  await popup.setViewportSize(TALL);
  const short = ask(app, "signTransaction", paymentFrom(account, network, [operations[0]]).toXDR());
  await popup.getByRole("button", { name: "Approve", exact: true }).waitFor();
  await popup.waitForTimeout(PAST_GUARD);
  assert.ok(await action(popup).isEnabled(), "a request that fits needs no scrolling");
  await popup.getByRole("button", { name: "Decline" }).click();
  assert.equal((await short).code, DECLINED);
}

async function checkDirectVisit({ context, url, walletUrl, watchErrors, checkAccessibility }) {
  const page = await context.newPage();
  watchErrors(page);
  await page.goto(walletUrl);
  await page.getByRole("heading", { name: "Apps open this window" }).waitFor();
  assert.equal(await page.getByRole("textbox").count(), 0);
  await checkAccessibility(page, "connect page without an app");
  const [own, main] = await Promise.all([walletUrl, url].map(async (address) => (await (await fetch(address)).text()).replaceAll("&#39;", "'")));
  assert.match(own, /worker-src 'self';/);
  assert.doesNotMatch(own, /walletconnect/i);
  assert.match(main, /connect-src[^;]*wss:\/\/relay\.walletconnect\.org/);
  await page.getByRole("link", { name: "Open the Connect page" }).click();
  await page.waitForURL(`${url}#connect`);
  await page.close();
}

export async function checkConnect({ context, wallet, url, directory, deployment, checkAccessibility, watchErrors, capture, report }) {
  const network = deployment.network_passphrase;
  const native = deployment.assets.find(({ code }) => code === "XLM").contract;
  const { server, url: appUrl } = await serveApp(bundleKit(directory));
  const walletUrl = `${url}connect.html`;
  const origin = new URL(appUrl).origin;
  await flows.createWallet(wallet);
  const first = await flows.newAccount(wallet);
  const stranger = Keypair.random();
  const app = await openApp(context, appUrl, walletUrl, watchErrors);

  const opened = context.waitForEvent("page");
  const connecting = ask(app, "connect");
  const popup = await opened;
  watchErrors(popup);
  await popup.setViewportSize(POPUP);
  await popup.getByRole("heading", { name: "Open your wallet" }).waitFor();
  assert.equal(await popup.locator("[data-origin]").textContent(), origin);
  await checkAccessibility(popup, "connect unlock");
  await popup.getByLabel("Password", { exact: true }).fill("wrong");
  await popup.getByRole("button", { name: "Open", exact: true }).click();
  await popup.getByText("This password does not open the wallet.").waitFor();
  await popup.getByLabel("Password", { exact: true }).fill(flows.PASSPHRASE);
  await popup.getByRole("button", { name: "Open", exact: true }).click();
  await popup.locator(`[data-account="${first}"]`).click();
  assert.equal(await popup.locator(".account-balance").count(), 0);
  await popup.getByRole("button", { name: "Show balances" }).click();
  await popup.getByText("Not funded yet").waitFor();
  await checkAccessibility(popup, "connect account");
  await capture(popup, "connect-account");
  await approve(popup, "Connect");
  assert.deepEqual(await connecting, { value: { address: first } });
  await popup.getByRole("heading", { name: "Done" }).waitFor();
  report("an app on another origin learns one account while the wallet is open in another tab");

  const payment = paymentFrom(first, network, [
    Operation.payment({ destination: stranger.publicKey(), asset: Asset.native(), amount: "12.5" }),
    Operation.accountMerge({ destination: stranger.publicKey() }),
  ]);
  const signing = ask(app, "signTransaction", payment.toXDR());
  await popup.getByRole("heading", { name: "Sign a transaction" }).waitFor();
  assert.equal(await action(popup).isDisabled(), true);
  assert.equal(await popup.locator("[data-step]").count(), 2);
  assert.match(await popup.locator('[data-step="1"]').innerText(), new RegExp(`12\\.5 XLM[\\s\\S]*${stranger.publicKey()}`));
  await popup.getByText("Read the warning for step 2").waitFor();
  await checkAccessibility(popup, "connect transaction");
  await capture(popup, "connect-transaction");
  await approve(popup);
  const { value } = await signing;
  assert.equal(value.signerAddress, first);
  const signed = TransactionBuilder.fromXDR(value.signedTxXdr, network);
  assert.deepEqual(signed.hash(), payment.hash());
  assert.ok(Keypair.fromPublicKey(first).verify(signed.hash(), signed.signatures[0].signature.value));
  report("a transaction is shown step by step, signed after approval, and unchanged");

  const skipping = new TransactionBuilder(new Account(first, "9223372036854775806"), { fee: FEE, networkPassphrase: network })
    .addOperation(Operation.manageData({ name: "a\u0301\u05d0", value: "1" }))
    .setMinAccountSequence("0")
    .setTimeout(0)
    .build();
  const skippingAnswer = ask(app, "signTransaction", skipping.toXDR());
  await popup.getByText("This can make every later transaction of the account impossible.").waitFor();
  await popup.getByText('"a\\u{301}\\u{5d0}"').waitFor();
  await popup.getByRole("button", { name: "Decline" }).click();
  assert.equal((await skippingAnswer).code, DECLINED);
  report("a skipped sequence number is flagged, and unusual characters are spelled out");

  for (const entry of unsignedEntry(native, first, stranger.publicKey())) {
    await authorizeEntry(
      entry,
      async (preimage) => {
        const answer = ask(app, "signAuthEntry", preimage.toXdr("base64"));
        await popup.getByRole("heading", { name: "Sign an authorization" }).waitFor();
        assert.match(await popup.locator('[data-step="1"]').innerText(), new RegExp(`Send 2 XLM to ${stranger.publicKey()}`));
        await popup.getByText("Details of step 1").click();
        assert.match(await popup.locator('[data-step="1"]').innerText(), /transfer[\s\S]*2 XLM/);
        await capture(popup, "connect-authorization");
        await approve(popup);
        const { value: result } = await answer;
        return { signature: Uint8Array.from(Buffer.from(result.signedAuthEntry, "base64")), publicKey: result.signerAddress };
      },
      VALID_LEDGERS,
      network,
    );
  }
  report("contract authorizations of both kinds are signed, and the Stellar SDK accepts the signatures");

  await checkReading({ app, popup, account: first, network, deployment });
  report("a long request needs reading to its end by keyboard or button, and a short one does not");

  const declining = ask(app, "signTransaction", payment.toXDR());
  await popup.getByRole("heading", { name: "Sign a transaction" }).waitFor();
  for (let click = 0; click < EARLY_CLICKS; click += 1) {
    await popup.mouse.click(1, 1);
    await popup.waitForTimeout(EARLY_CLICK_PAUSE);
  }
  assert.ok(await popup.getByRole("button", { name: "Approve" }).isDisabled(), "steady clicking must not reach the approval");
  assert.equal(await action(popup).textContent(), "Approve", "only the pause may hold this request back");
  await popup.getByRole("button", { name: "Decline" }).click();
  await popup.setViewportSize(POPUP);
  const declined = await declining;
  assert.equal(declined.code, DECLINED);

  const foreign = paymentFrom(stranger.publicKey(), network, [Operation.accountMerge({ destination: first })]).toXDR();
  const probing = ask(app, "signTransaction", foreign, { address: stranger.publicKey() });
  await popup.getByText("This account is not in this wallet").waitFor();
  await popup.waitForTimeout(1_000);
  assert.ok(await popup.getByRole("button", { name: "Approve" }).isDisabled());
  await popup.getByRole("button", { name: "Decline" }).click();
  assert.deepEqual(await probing, declined);
  report("declining works, and a request for a foreign account looks the same to the app");

  assert.equal((await ask(app, "signTransaction", foreign)).code, INVALID);
  assert.equal((await ask(app, "signTransaction", payment.toXDR(), { networkPassphrase: OTHER_NETWORK })).code, INVALID);
  assert.equal((await ask(app, "signTransaction", "AAAA")).code, INVALID);
  assert.equal((await ask(app, "signAuthEntry", payment.toXDR())).code, INVALID);
  signed.sign(stranger);
  const bump = TransactionBuilder.buildFeeBumpTransaction(Keypair.fromPublicKey(first), String(Number(FEE) * 2), signed, network);
  assert.ok(bump instanceof FeeBumpTransaction);
  assert.equal((await ask(app, "signTransaction", bump.toXDR())).code, INVALID);
  report("requests for another network, fee bumps and malformed requests are refused");

  const title = await popup.getByRole("heading", { level: 1 }).textContent();
  await popup.evaluate((request) => {
    window.dispatchEvent(new MessageEvent("message", { data: request, origin: "https://rival.example", source: window.opener }));
    window.dispatchEvent(new MessageEvent("message", { data: { ...request, id: "self" }, origin: window.location.origin, source: window }));
  }, { protocol: "tacita-connect/1", type: "request", id: "rival", request: { kind: "connect" } });
  await popup.waitForTimeout(300);
  assert.equal(await popup.getByRole("heading", { level: 1 }).textContent(), title);
  assert.equal(await popup.locator("[data-origin]").textContent(), origin);
  report("messages from another origin or another window are ignored");

  const second = await flows.newAccount(wallet);
  const switching = ask(app, "connect");
  await popup.getByRole("heading", { name: "Connect an account" }).waitFor();
  if ((await popup.locator(`[data-account="${second}"]`).count()) === 0) await popup.getByRole("button", { name: "Check again" }).click();
  await popup.locator(`[data-account="${second}"]`).click();
  await approve(popup, "Connect");
  assert.deepEqual(await switching, { value: { address: second } });
  const stale = ask(app, "connect");
  await popup.locator(`[data-account="${second}"]`).click();
  await wallet.evaluate(
    () =>
      new Promise((resolve, reject) => {
        const request = indexedDB.open("wallet");
        request.onerror = reject;
        request.onsuccess = () => {
          const erasing = request.result.transaction("records", "readwrite");
          erasing.objectStore("records").clear();
          erasing.oncomplete = resolve;
        };
      }),
  );
  await approve(popup, "Connect");
  await popup.getByRole("heading", { name: "No disposable account yet" }).waitFor();
  await popup.getByRole("button", { name: "Decline" }).click();
  assert.equal((await stale).code, DECLINED);
  report("an account of an erased wallet is not shared");

  await popup.getByRole("button", { name: "Lock" }).click();
  assert.equal((await ask(app, "signTransaction", "AAAA")).code, INVALID);
  const waiting = ask(app, "connect");
  await popup.getByRole("heading", { name: "Open your wallet" }).waitFor();
  await popup.close();
  assert.equal((await waiting).code, DECLINED);
  report("new accounts appear, the window locks, and closing it counts as declining");

  await checkDirectVisit({ context, url, walletUrl, watchErrors, checkAccessibility });
  report("connect.html opened directly only points to the Connect page, and its policy has no WalletConnect");
  server.close();
}
