# Web app

`packages/web` is a static page. The wallet and prover run as WASM in a web worker, and every wallet call goes through `src/wallet/worker.ts`.

## Demo

```sh
scripts/demo
```

One command builds and starts the indexer, the relayer, the faucet and the web app on Stellar testnet and prints the page address. The first run creates a relayer and a faucet account in `.services` and funds them through friendbot. Ctrl-C stops what the command started. Services that already answer on the ports are used and left running. `DEMO_INDEXER_PORT`, `DEMO_RELAYER_PORT`, `DEMO_FAUCET_PORT` and `DEMO_WEB_PORT` change the ports, 8701, 8702, 8703 and 4173 by default. Logs go to `.services`.

In a new wallet, "Get 100 test XLM" pays a deposit from the faucet into the sealed balance. No extension or Stellar account is needed. The faucet's account, the amount, the time and the note's `inner` are public. The faucet also sees the browser's network address.

## Run

```sh
scripts/build-client-web web packages/web/src/wasm
scripts/build-web-fixture
cd packages/web && bun install
bun run dev
bun run fixture
bun run build
```

- `dev` and `build` use the testnet deployment in `deployments/testnet.json`, read at build time.
- `fixture` starts a local server with the relayer, faucet, indexer and RPC answers the page needs. It keeps a real commitment tree and verifies real proofs, but nothing reaches Stellar. A build in this mode is refused.
- `WEB_RELAYER_URL`, `WEB_INDEXER_URL` and `WEB_FAUCET_URL` set the services at build time. Defaults: ports 8702, 8701 and 8703 on `http://127.0.0.1`. An empty `WEB_FAUCET_URL` removes the faucet from the page. They also go into the content security policy.
- The page reads Stellar through `rpc_urls` of the deployment, in order of preference. All of them go into the content security policy, and Settings names them.
- Without an indexer the page reads events from Stellar RPC, which keeps about seven days.

## Rules the page follows

- **Pages:** each page has its own URL hash, such as `#send` or `#accounts/2`. Accounts appear there by number, so no address ends up in the browser history.
- **Public account:** derived from the seed under its own label, apart from the disposable accounts ([SPEC.md](../SPEC.md)). It signs only the pool deposit the user reviewed, in the worker, for at most 2 XLM of fee and 5 minutes. It holds XLM only and cannot connect to apps.
- **Total on Overview:** an estimate from the swap price of 1 TUSDC. The Stellar server never gets the held balance.
- **Seed:** encrypted with AES-GCM under a PBKDF2-SHA-256 key (600,000 rounds) in IndexedDB. It is decrypted only in the worker, except when the user creates it or asks to see it.
- **Submitted is not confirmed.** A spend is confirmed when its nullifiers and commitments appear in pool events that match the root on chain.
- **A refusal frees nothing.** The relayer may keep the proof, so the notes stay reserved until the expiry ledger. The only retry offered is the same proof.
- **One open spend at a time.** While a spend may still land, another one is refused, also from other notes.
- **Outputs in the pool mean executed.** If the pool holds the outputs of a spend but the indexer names other nullifiers, the page says that it was executed and must not be repeated.
- **A restored wallet waits.** After a restore from the seed, spending starts about 12 minutes later (144 ledgers), because a payment sent from another device may still land. Deposits work at once.
- **A faucet request keeps its `inner`.** It is stored encrypted for 720 ledgers, about an hour. After a reload, a lost answer or a refusal the page asks for the same deposit again, so it is paid once. While no Stellar server answers it keeps asking. When the faucet itself is unavailable, its button returns by itself.
- **Stellar servers:** a server must serve the right network and be at most 6 ledgers behind the others. When it fails, or its pool state does not match the events, the page repeats the whole read on the next one and later returns to the first. While none answers it says "Reconnecting to Stellar", marks the balance as not current and tries again every 3 seconds, without a reload.
- **A signed deposit is sent unchanged** until one server accepts it. After a lost answer a refusal is not reported as a failure, because the deposit may have landed.
- **Product name:** `src/product.ts`.

## Check

`scripts/check-web` runs the typecheck, production build and browser flows with real proofs, including outages of the Stellar servers. `--testnet` adds a read-only pass against the live pool. Screenshots go to `target/web-screenshots`.

`scripts/web-live` creates a wallet, funds it from the faucet and makes a real swap, private transfer and withdrawal on testnet in headless Chrome, against a running `scripts/demo`, and confirms each on Horizon and Stellar RPC. It spends test funds, so run it by hand. `WEB_LIVE_SEED_FILE`, a file with a seed, uses that wallet instead of a new one; a restored wallet first waits about 12 minutes before it may spend. `WEB_LIVE_PAYEE` is the Stellar address that receives the withdrawal; without it nothing is withdrawn. Screenshots go to `target/live-screenshots`, or to `WEB_LIVE_SCREENSHOTS`.
