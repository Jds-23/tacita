# Web app

`packages/web` is a static page. The wallet and prover run as WASM in a web worker, and every wallet call goes through `src/wallet/worker.ts`.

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
- Without an indexer the page reads events from Stellar RPC, which keeps about seven days.

## Rules the page follows

- **Seed:** encrypted with AES-GCM under a PBKDF2-SHA-256 key (600,000 rounds) in IndexedDB. It is decrypted only in the worker, except when the user creates it or asks to see it.
- **Submitted is not confirmed.** A spend is confirmed when its nullifiers and commitments appear in pool events that match the root on chain.
- **A refusal frees nothing.** The relayer may keep the proof, so the notes stay reserved until the expiry ledger. The only retry offered is the same proof.
- **Product name:** `src/product.ts`.

## Check

`scripts/check-web` runs the typecheck, production build and browser flows with real proofs. `--testnet` adds a read-only pass against the live pool. Screenshots go to `target/web-screenshots`.
