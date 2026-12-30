# Connect

An app can ask a Tacita disposable account for its address and its signature in two ways. A disposable account is an ordinary public Stellar account with no on-chain link to you. With `packages/connect` (`@tacita/connect`), the app opens a Tacita window and you approve each request there. With [WalletConnect](#connect-with-walletconnect), you paste the app's link into Tacita and approve each request in that tab. The app never receives a key.

Testnet only. The kit and the wallet are unaudited.

## With Stellar Wallets Kit

Add one line to the module list:

```ts
import { Networks, StellarWalletsKit } from "@creit-tech/stellar-wallets-kit";
import { TacitaModule } from "@tacita/connect/wallets-kit";

StellarWalletsKit.init({ network: Networks.TESTNET, modules: [...yourModules, new TacitaModule()] });
```

"Tacita" then appears in `StellarWalletsKit.authModal()`, and `signTransaction` and `signAuthEntry` work as usual. `TACITA_ID` is `"tacita"`. `new TacitaModule({ walletUrl })` uses another wallet page. The default is `https://tacita.joydeeeep.com/connect.html`.

## Without the kit

```ts
import { TacitaConnect } from "@tacita/connect";

const tacita = new TacitaConnect();
button.onclick = async () => {
  const { address } = await tacita.connect();
};
```

## Methods

| Method | Result |
|---|---|
| `new TacitaConnect({ walletUrl? })` | `walletUrl` must use https, or http on `localhost` or `127.0.0.1` |
| `connect()` | `{ address }`, the account you chose in the window |
| `address` | The connected address, or `undefined` |
| `signTransaction(xdr, { address?, networkPassphrase? })` | `{ signedTxXdr, signerAddress }` |
| `signAuthEntry(preimageXdr, { address?, networkPassphrase? })` | `{ signedAuthEntry, signerAddress }` |
| `disconnect()` | Forgets the address and closes the window |

`address` defaults to the connected one and `networkPassphrase` to testnet. Any other network is refused. One request can be open at a time.

`signAuthEntry` takes a base64 `HashIdPreimage`. `signedAuthEntry` is the base64 of a 64-byte signature over the SHA-256 of it. With `@stellar/stellar-sdk`:

```ts
await authorizeEntry(
  entry,
  async (preimage) => {
    const { signedAuthEntry } = await tacita.signAuthEntry(preimage.toXdr("base64"));
    return { signature: Uint8Array.from(atob(signedAuthEntry), (c) => c.charCodeAt(0)), publicKey: address };
  },
  validUntilLedger,
  Networks.TESTNET,
);
```

With this signature another account can submit the transaction and pay the fee. The chain shows both accounts.

## Errors

Every method rejects with a `TacitaConnectError` that has a `code` and a `message`.

| Code | Meaning |
|---|---|
| `-1` | Internal: the browser blocked the window, it did not load, or the wallet could not complete the request |
| `-3` | Invalid: a bad `walletUrl`, a malformed request, another network, no address, a request while one is open, or `signMessage` |
| `-4` | You declined, closed the window or called `disconnect()` while a request was open |

## Messages and origins

1. The app opens `walletUrl` with `window.open`.
2. The window tells its opener that it is ready. This message holds no data.
3. The app sends the request to the wallet's origin only, with a random id.
4. You open your wallet with your passphrase if needed, read the request and decide.
5. The window sends the answer, with the same id, to the app's origin only. It stays open for the next request.

The kit accepts messages only from the window it opened and from the origin of `walletUrl`. The wallet accepts messages only from its opener. The app must use https, or http on `localhost` or `127.0.0.1`. The window serves only the app origin that sent it the earliest request. The window does not work inside a frame.

## What an app learns

Through the window, it learns:

- the address you choose, and with it that account's public balance and history;
- the signatures you approve;
- what any website sees, such as your IP address.

It does not learn your seed, your passphrase, your other accounts or your private balance.

**Using the same account in two apps links them.** Use one account for each app. An app that is given your address can also pass it to others.

The wallet window reads balances only when you press "Show balances". The Stellar server it asks then sees your IP address and all your disposable accounts together.

The app can replace the page in the window it opened. Check the address bar before you type your passphrase.

## Connect with WalletConnect

An app that already offers WalletConnect on `stellar:testnet` needs no change and no kit of ours. On 30 December 2026 we tried it with [Blend's testnet site](https://testnet.blend.capital), which is not ours and was not changed: a disposable account got 20 XLM from a private balance, supplied 5 XLM, withdrew it, and the rest went back to the private balance.

| Step | Transaction |
|---|---|
| Fund the account | [`fac2f82b`](https://stellar.expert/explorer/testnet/tx/fac2f82bb70ea47f51e17e844f7d42ade7d79eaf5b33d67526e7fc611eea8758) |
| Supply 5 XLM on Blend | [`b8077310`](https://stellar.expert/explorer/testnet/tx/b807731058179fd12cb4efa90f263232d6f8a46ca6d60271bae8b84957324fcb) |
| Withdraw from Blend | [`1365eea7`](https://stellar.expert/explorer/testnet/tx/1365eea7633484ad6e5757b1ba023f1ea8822e25e471f1cf23a600b905174c64) |
| Shield back | [`6534fb6d`](https://stellar.expert/explorer/testnet/tx/6534fb6df1957b973b682e25cbdef08111c7fb1446673d4f3f4321b310feac0f) |

On Blend's site, wait a few seconds before you open the wallet list, or WalletConnect is still marked "Install". Reloading its page can drop the connection.

1. In the app, choose WalletConnect and copy the link.
2. In Tacita, open Connect, paste the link and press Continue.
3. Pick a new disposable account and the amount to use, or an account you already have. A new one is created and funded from your sealed balance first.
4. Approve the connection.
5. Each later request appears on the Connect page, and the sidebar shows a count. Read it to the end, then approve or decline.

Keep the tab open. Sessions are kept only in memory, so Lock, the idle lock, closing the tab or reloading it ends the session. To continue, copy a new link in the app.

| Accepted | Value |
|---|---|
| Chain | `stellar:testnet` |
| Methods | `stellar_signXDR`, `stellar_signAuthEntry` |

Sign-and-submit and message signing are not supported. The app must send a signed transaction to the network itself.

The wallet serves one app at a time. A request expires after at most five minutes.

The name the app shows is its own claim. Tacita shows whether WalletConnect saw the link come from the app's web address. That does not protect you from a page that passes on a link from the real app, so only paste a link you copied in the app yourself.

The WalletConnect library runs in its own worker with an opaque origin: it has no access to the page, the wallet's storage or any key. It passes on the signed statement about the web address, and the page checks its signature, expiry and address itself with the key from `verify.walletconnect.org`. The page cannot check that the statement belongs to this very message, because only the library sees the encrypted message. So a compromised library could reuse a fresh statement made for another message, hide a warning or change what the app asked. It cannot sign anything: you see every request decoded from the exact bytes that are signed.

The app learns one address, the one you pick, with that account's public balance and history, and the signatures you approve. Messages between the app and Tacita are encrypted and pass through the WalletConnect relay. The relay sees your IP address, your browser and system, the wallet's web address, the timing of messages and the project id. It gets a new client id for each connection, but it can link connections made from one IP address. The page also asks `verify.walletconnect.org` for the key that checks where a link came from.

The WalletConnect SDK is pinned to 2.21.8, the last release under Apache-2.0. That version no longer gets updates.

`WEB_WALLETCONNECT_ID` sets the Reown project id when the wallet is built. An empty value turns the feature off.

## Limits

- Testnet only.
- No `signMessage` and no fee bump transactions.

The window that the kit opens also has these limits:

- The request that opens the window must come from a click, or the browser blocks it.
- Keep the window open. A later request reuses it, also after `await`. If you close it, connect again from a click.
- A page served with `Cross-Origin-Opener-Policy: same-origin` cannot use it, because the header cuts the link between the page and the window.
- The kit is not published on npm. Build it from this repository: `cd packages/connect && bun install && bun run build`, then add it with a `file:` path.

The kit and the wallet are unaudited.

## Example

`packages/connect-example` is a small app built on Stellar Wallets Kit 2.8.0. It connects, sends an XLM payment, and makes a transfer whose fee another account pays: a throwaway sponsor that friendbot funds. It compiles the kit from `packages/connect/src`, so `packages/connect` needs no build first.

```sh
cd packages/connect-example
bun install
bun run dev
```

The page is at `http://127.0.0.1:5190`. It expects the wallet at `http://127.0.0.1:5180/connect.html`, which [docs/web.md](web.md) shows how to run. `VITE_WALLET_URL` sets another one:

```sh
VITE_WALLET_URL=https://tacita.joydeeeep.com/connect.html bun run dev
```

Run an app on a different origin from the wallet. The example refuses to start on the wallet's origin.

To try WalletConnect without a third-party site, set `VITE_WALLETCONNECT_ID` to a Reown project id. The example then also offers the kit's WalletConnect module, limited to `stellar:testnet`. Press Connect wallet, choose WalletConnect and copy the link. Without the variable the module is not loaded.

```sh
VITE_WALLETCONNECT_ID=<project id> bun run dev
```

The example lists its wallet modules one by one. In our Vite build, the kit's `defaultModules()` failed because its MetaMask dependency imports another kit package that is not installed.
