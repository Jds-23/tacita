import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { Account, Address, Asset, Contract, FeeBumpTransaction, Keypair, Operation, TransactionBuilder, authorizeEntry, nativeToScVal, xdr } from "@stellar/stellar-sdk";
import * as flows from "./flows.mjs";

const INVALID = -3;
const DECLINED = -4;
const FEE = "10000";
const VALID_LEDGERS = 1_000_000;
const OTHER_NETWORK = "Public Global Stellar Network ; September 2015";
const POPUP = { width: 420, height: 680 };
const GUARD_MARGIN = 100;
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

function paymentFrom(source, network, operations) {
  const builder = new TransactionBuilder(new Account(source, "7"), { fee: FEE, networkPassphrase: network });
  for (const operation of operations) builder.addOperation(operation);
  return builder.setTimeout(0).build();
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

async function approve(popup, name = "Approve") {
  const button = popup.getByRole("button", { name, exact: true });
  await button.waitFor();
  await popup.waitForTimeout(GUARD_MARGIN);
  await button.click();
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
  await popup.getByLabel("Passphrase").fill("wrong");
  await popup.getByRole("button", { name: "Open", exact: true }).click();
  await popup.getByText("This passphrase does not open the wallet.").waitFor();
  await popup.getByLabel("Passphrase").fill(flows.PASSPHRASE);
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
  assert.equal(await popup.getByRole("button", { name: "Approve" }).isDisabled(), true);
  assert.equal(await popup.locator("[data-step]").count(), 2);
  assert.match(await popup.locator('[data-step="1"]').innerText(), new RegExp(`12\\.5 XLM[\\s\\S]*${stranger.publicKey()}`));
  await popup.getByText("Read the warning in step 2").waitFor();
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

  const declining = ask(app, "signTransaction", payment.toXDR());
  await popup.getByRole("heading", { name: "Sign a transaction" }).waitFor();
  for (let click = 0; click < EARLY_CLICKS; click += 1) {
    await popup.mouse.click(1, 1);
    await popup.waitForTimeout(EARLY_CLICK_PAUSE);
  }
  assert.ok(await popup.getByRole("button", { name: "Approve" }).isDisabled(), "steady clicking must not reach the approval");
  await popup.getByRole("button", { name: "Decline" }).click();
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
  server.close();
}
