# Web app

`packages/web` is a static page. The wallet and prover run as WASM in a web worker, and every wallet call goes through `src/wallet/worker.ts`.

## Demo

```sh
scripts/demo
```

One command builds and starts the indexer, the relayer and the web app on Stellar testnet and prints the page address. The first run creates a relayer account in `.services` and funds it through friendbot. Ctrl-C stops what the command started. Services that already answer on the ports are used and left running. `DEMO_INDEXER_PORT`, `DEMO_RELAYER_PORT` and `DEMO_WEB_PORT` change the ports, 8701, 8702 and 4173 by default. Logs go to `.services`.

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
- `fixture` starts a local server with the relayer, indexer and RPC answers the page needs. It keeps a real commitment tree and verifies real proofs, but nothing reaches Stellar. A build in this mode is refused.
- `WEB_RELAYER_URL` and `WEB_INDEXER_URL` set the services at build time. Defaults: `http://127.0.0.1:8702` and `http://127.0.0.1:8701`. They also go into the content security policy.
- The page reads Stellar through `rpc_urls` of the deployment, in order of preference. All of them go into the content security policy, and the footer names them.
- Without an indexer the page reads events from Stellar RPC, which keeps about seven days.

## Rules the page follows

- **Seed:** encrypted with AES-GCM under a PBKDF2-SHA-256 key (600,000 rounds) in IndexedDB. It is decrypted only in the worker, except when the user creates it or asks to see it.
- **Submitted is not confirmed.** A spend is confirmed when its nullifiers and commitments appear in pool events that match the root on chain.
- **A refusal frees nothing.** The relayer may keep the proof, so the notes stay reserved until the expiry ledger. The only retry offered is the same proof.
- **Stellar servers:** a server must serve the right network and be at most 6 ledgers behind the others. When it fails, or its pool state does not match the events, the page repeats the whole read on the next one and later returns to the first. While none answers it says "Reconnecting to Stellar", marks the balance as not current and tries again every 3 seconds, without a reload.
- **A signed deposit is sent unchanged** until one server accepts it. After a lost answer a refusal is not reported as a failure, because the deposit may have landed.
- **Product name:** `src/product.ts`.

## Check

`scripts/check-web` runs the typecheck, production build and browser flows with real proofs, including outages of the Stellar servers. `--testnet` adds a read-only pass against the live pool. Screenshots go to `target/web-screenshots`.

`scripts/web-live` makes a real swap, private transfer and withdrawal on testnet in headless Chrome, against a running `scripts/demo`, and confirms each on Horizon and Stellar RPC. It spends test funds, so run it by hand. `WEB_LIVE_SEED_FILE` is a file with the seed of a wallet that has at least 10 XLM in the pool, `WEB_LIVE_PAYEE` the Stellar address that receives the withdrawal. Screenshots go to `target/live-screenshots`.
