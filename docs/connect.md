# Connect

`packages/connect` (`@tacita/connect`) lets an app ask a Tacita disposable account for its address and its signature. A disposable account is an ordinary public Stellar account with no on-chain link to you. The app opens a Tacita window, and you approve each request there. The app never receives a key.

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

It learns:

- the address you choose, and with it that account's public balance and history;
- the signatures you approve;
- what any website sees, such as your IP address.

It does not learn your seed, your passphrase, your other accounts or your private balance.

**Using the same account in two apps links them.** Use one account for each app. An app that is given your address can also pass it to others.

The wallet window reads balances only when you press "Show balances". The Stellar server it asks then sees your IP address and all your disposable accounts together.

The app can replace the page in the window it opened. Check the address bar before you type your passphrase.

## Limits

- Testnet only.
- No `signMessage` and no fee bump transactions.
- The request that opens the window must come from a click, or the browser blocks it.
- Keep the window open. A later request reuses it, also after `await`. If you close it, connect again from a click.
- A page served with `Cross-Origin-Opener-Policy: same-origin` cannot work, because the header cuts the link between the page and the window.
- Not published on npm. Build it from this repository: `cd packages/connect && bun install && bun run build`, then add it with a `file:` path.
- Unaudited.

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

The example lists its wallet modules one by one. In our Vite build, the kit's `defaultModules()` failed because its MetaMask dependency imports another kit package that is not installed.
