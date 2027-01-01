# Tacita

**Swap, send and use Stellar apps without showing it was you. Live on Stellar testnet.** You trade on a public exchange, and the public record does not say who traded.

**Try it: [tacita.joydeeeep.com](https://tacita.joydeeeep.com).** Create a wallet, press **Get 100 test XLM** and swap. You need no extension, account or money.

> **Unaudited testnet prototype. Do not use it with real funds.** A swap hides who traded. It does not hide the assets, the amounts or the time.

- **The problem.** On a public ledger, one trade from your account shows everyone your balance, your history and your next move.
- **What this does.** You put tokens into a shared pool once. After that, the pool trades for you. Observers see that *someone* in the pool traded, and at what price.
- **Use other apps.** Paste a WalletConnect link and choose an amount. Tacita creates a new account, funds it from your private balance and connects it. We [tested this with Blend](docs/connect.md#connect-with-walletconnect).
- **How it is checked.** Your own device makes a proof that you own the money. A Stellar contract checks the proof, trades on Soroswap and stores what you bought as a new private balance, all in one transaction.
- **What is different.** The proofs are built from hash functions. They use no elliptic curve and need no trusted setup.

## Who it is for

- **Businesses and treasuries** that pay or trade from one known Stellar account and do not want competitors to follow it.
- **People paid in one token who want another** without linking the trade to their public account.
- **Wallet developers** who want to offer private swaps on an exchange that already has liquidity.

It is not for someone who must hide the size of a trade. The size is public.

## What is public, what stays hidden

| Action | Anyone can see | Stays hidden |
|---|---|---|
| Deposit | Your account, the token, the amount, the time | Nothing yet |
| **Swap** | Both tokens, the amount sold, the amount bought, the lowest price accepted, the fee, the time, the account that submitted it | **Who traded**, which deposit paid for it, the change left over, who owns the bought tokens |
| Private transfer | That a transfer happened, the time, the account that submitted it | Sender, receiver, token and amount |
| Withdrawal | The receiving account, the token, the amount, the fee, the time | Which deposit or swap the money came from |
| Using an app | The new account, that the pool funded it, the amount, and everything it does afterwards | Whose private balance paid for it |

The web app calls a deposit **Shield** and a withdrawal **Unshield**.

Three things can still give you away:

- **Matching amounts or timing.** If you deposit an unusual amount and then swap exactly that amount, the two are easy to link. The same goes for funding an app account and using it right away.
- **A small pool.** You hide among the other people who hold the same token in the pool. This testnet pool has almost no users, so it shows the mechanism, not real anonymity.
- **Submitting it yourself.** The account that sends the transaction is public. A relayer, a service that submits for you, fixes that, but it can see your internet address.

## How it works

```mermaid
flowchart LR
    subgraph device["Your device"]
        W["Wallet<br/>holds the keys"] --> P["Prover<br/>makes the proof"]
    end
    P -->|"proof and order"| R["Relayer<br/>submits and pays the network fee"]
    subgraph tx["One Stellar transaction: all of it happens, or none"]
        C["Pool contract"] -->|"1. is the proof valid?"| V["Verifier contract"]
        C -->|"2. sell token A"| S["Soroswap, through an adapter"]
        S -->|"3. token B"| C
        C -->|"4. store a new private note"| N["List of notes"]
    end
    R --> C
```

1. **Notes.** Your balance in the pool is a set of notes. The chain stores only a fingerprint of each note.
2. **Spending.** The proof says: "I own a note in this pool, it has not been spent, and the amounts add up." It does not say which note. A one-time marker stops the same note from being spent twice.
3. **The order is locked to the proof.** The token bought, the lowest price, the fee, the relayer and the new owner are all tied to the proof. Change one of them and the proof fails. A relayer can refuse your order, but it cannot edit it.
4. **You get the real price.** The contract measures what the exchange paid and writes that amount into your new note.

The administrator can list tokens and exchanges and can pause deposits and swaps. The contract gives them no way to move funds, pause withdrawals or replace the verifier.

More detail: [SPEC.md](SPEC.md), [docs/circuit.md](docs/circuit.md), [docs/contracts.md](docs/contracts.md), [docs/api.md](docs/api.md), [docs/connect.md](docs/connect.md).

<!-- BEGIN TESTNET RECORD: the only place with addresses, hashes and per-transaction numbers. Replace as one block after a redeploy. -->
## Testnet record

**Every transaction here is our own test.** They are not trades by real users. We read each one back from the chain on 27 December 2026.

### Contracts

| Contract | Address |
|---|---|
| Pool | [`CCUYE6M6OQIGCFRLHDSZQMMZRDET55UAXGO2GUYBX3SW7VK7TGZUI65F`](https://stellar.expert/explorer/testnet/contract/CCUYE6M6OQIGCFRLHDSZQMMZRDET55UAXGO2GUYBX3SW7VK7TGZUI65F) |
| Verifier | [`CD4XH62TJ22H2QZJAO5HGHF5FNEFBG2OL3THR533S7HHBDFDNBMO7CS4`](https://stellar.expert/explorer/testnet/contract/CD4XH62TJ22H2QZJAO5HGHF5FNEFBG2OL3THR533S7HHBDFDNBMO7CS4) |
| Soroswap adapter | [`CDIIHQ2JAMME5WAWQBOD3GFPTKGUO6GAPEVEDFBJTKOYTQWUBIUYYEII`](https://stellar.expert/explorer/testnet/contract/CDIIHQ2JAMME5WAWQBOD3GFPTKGUO6GAPEVEDFBJTKOYTQWUBIUYYEII) |

The code hash of each contract on chain equals the one in [deployments/testnet.json](deployments/testnet.json). TUSDC is our own test token, not Circle's USDC. We also funded the Soroswap pair it trades on.

### From the browser, through the relayer

The browser made these proofs. The faucet paid the deposit, and the relayer sent the rest.

| What happened | Date | Transaction |
|---|---|---|
| Faucet deposit of 100 XLM into a new wallet | 27 December | [`b5e685fd…`](https://stellar.expert/explorer/testnet/tx/b5e685fd760f865ea8ee342e014367db3acc21c091a73ef32592443aa455ad65) |
| **Private swap:** 15 XLM out, 0.23 of it as fee, 5.505726 TUSDC bought | 27 December | [`5a8aa1be…`](https://stellar.expert/explorer/testnet/tx/5a8aa1bef5811fc6e9fb4ac7f646526e722b95b9faa2a17fffc74e3f77a4e56c) |
| Private swap: 5 XLM out, 0.23 of it as fee, 1.7914083 TUSDC bought | 25 December | [`8158a78e…`](https://stellar.expert/explorer/testnet/tx/8158a78e6ef6cb54cd8105c3bc58179f4a7dc0748808058afa1387908316ab38) |
| Private transfer; token and amount are not shown | 25 December | [`f4a8d73e…`](https://stellar.expert/explorer/testnet/tx/f4a8d73e8d5b8e1acd772af3698db9b504744522746620192a52c40681749213) |
| Withdrawal of 3 XLM, 0.16 of it as fee | 25 December | [`8722631c…`](https://stellar.expert/explorer/testnet/tx/8722631cba828e2dd1ebe06484753d62e707c7802073bb264453d1ddfe549d2b) |

### Automated run, with a theft attempt

This run of 25 December uses the native prover and three test accounts. Its raw output is [deployments/testnet-results.json](deployments/testnet-results.json).

| Label | What happened | Result | Transaction |
|---|---|---|---|
| T1 | Deposit of 50 XLM | Success | [`9278e484…`](https://stellar.expert/explorer/testnet/tx/9278e484b4d8094d80152a33af739e7e4d1333901248861ea72cac1469e0ce6c) |
| T2 | Second deposit of 50 XLM | Success | [`c210f0cd…`](https://stellar.expert/explorer/testnet/tx/c210f0cd256b3854b3bb9c2b7c87346d3465e8c634f798a352d87f695b79261a) |
| T3 | Private transfer; token and amount are not shown | Success | [`9f089914…`](https://stellar.expert/explorer/testnet/tx/9f089914692c4f49f2fdc86681e1cf6219861d132a190a30ba1042e8e3d80de4) |
| T4 | Withdrawal of 10 XLM, 0.1 of it as fee | Success | [`dd065748…`](https://stellar.expert/explorer/testnet/tx/dd0657486264b5d0fb50e57550c46ba95647dbaa5b4008fb9394bd0dc7fdf3c2) |
| T5 | **Theft attempt:** the proof of T6, with the new owner replaced | **Failed, as intended** | [`8d1d1abc…`](https://stellar.expert/explorer/testnet/tx/8d1d1abc9a93060e3a4cf8b09c998187b3e8ea594f48df5b93c951beb0c395ac) |
| T6 | **Private swap:** 15 XLM out, 0.1 of it as fee, 5.6608816 TUSDC bought | Success | [`aa632235…`](https://stellar.expert/explorer/testnet/tx/aa632235691813a8d343171431430b7547b083801eba6c38c012074054f678ec) |
| T7 | An ordinary trade that moved the price | Success | [`6d13369d…`](https://stellar.expert/explorer/testnet/tx/6d13369d7bb27f26de32da1fa000878eb1ca2c05cfc33238972e3c8251310d53) |
| T8 | Private swap prepared before T7: 10 XLM out, 0.1 of it as fee, 3.7286178 TUSDC bought | Success | [`e5fe5c19…`](https://stellar.expert/explorer/testnet/tx/e5fe5c193bd7941f6df514fa25240744ee1ab324828d693669b76494026dd4fe) |

**About T5.** It plays a dishonest relayer. It was sent from the test's relayer account, and the thief's note is a placeholder value (32 bytes of `01`). T5 and T6 carry the same proof, byte for byte. T5 was processed first and failed; T6 came two ledgers later and worked. The verifier rejected T5 with error 8, which the pool reports as error 15, `ProofRejected`.

### Measured on testnet

| Step | CPU instructions (limit 400M) | Transaction size (limit 132,096 B) | Fee |
|---|---|---|---|
| Swap (T6) | 234.1M | 85,028 B | 0.129 XLM |
| Swap after a price move (T8) | 234.1M | 85,308 B | 0.119 XLM |
| Private transfer (T3) | 230.1M | 87,080 B | 0.118 XLM |
| Withdrawal (T4) | 230.1M | 84,732 B | 0.118 XLM |
| First deposit (T1) | 9.5M | 1,384 B | 0.393 XLM |
| Second deposit (T2) | 9.7M | 1,384 B | 0.025 XLM |

Most of each fee is storage rent, which changes with network conditions. The first deposit also paid to create new storage.

| Off chain | Measured | Where |
|---|---|---|
| Making a proof in the browser | 0.41 to 0.54 s | Chrome 139 on an Apple silicon Mac, in a Web Worker |
| Proof size | 80.1 to 83.0 KB | Browser and native runs |
| Checking one proof | 211.7M to 216.9M CPU instructions | Local contract host |
| Verifier contract size | 124,625 B (limit 131,072 B) | Build |

<!-- END TESTNET RECORD -->

## Status

| Part | State |
|---|---|
| Pool, verifier and adapter contracts | Working on testnet with real proofs |
| Prover, native and browser | Working. The browser check makes proofs in Chrome and the compiled verifier accepts them in a local contract host |
| Command-line wallet | Working. It has swapped on testnet through the relayer |
| Relayer, indexer and faucet | Working on testnet, [hosted on one server](docs/hosting.md) and run locally by `scripts/demo` |
| Web app | Working on testnet: faucet, swap, private transfer, withdrawal, a built-in public account, and disposable accounts for other apps |
| App connections | Working on testnet with Blend over WalletConnect: supply and withdraw. Tried in Chrome only |

**Test stand-in.** `contracts/stub-verifier` accepts fake proofs and exists only for local checks. The deployment script refuses to deploy it.

## How to run

You need a recent stable Rust, [Stellar CLI](https://developers.stellar.org/docs/tools/cli) 30, Node, Bun, `jq`, `rg` (ripgrep) and Google Chrome. We used Rust 1.100.1, Stellar CLI 30.0.1, Node 23.11.1 and Bun 1.2.21 on macOS.

```sh
rustup target add wasm32v1-none wasm32-unknown-unknown
```

### Start the demo on your computer

```sh
scripts/demo
```

This builds and starts the indexer, relayer, faucet and web app against the testnet contracts above. The first build takes several minutes. It creates its own test accounts and funds them through friendbot, so it needs no keys and no settings. Then:

1. Open http://127.0.0.1:4173 and create a wallet.
2. Press **Get 100 test XLM**. No wallet extension is needed.
3. Swap some XLM into TUSDC. The page shows what becomes public before you confirm, and links to the transaction afterwards.

Ctrl-C stops everything. Ports and logs: [docs/web.md](docs/web.md).

### Look at the live pool from the command line

This creates an empty wallet, downloads the pool's events and checks them against the state on chain. It sends no transaction. You choose a passphrase when asked.

```sh
cargo build --release --package cli
target/release/tacita --wallet ./demo-wallet init
target/release/tacita --wallet ./demo-wallet sync
```

Without an indexer, `sync` works only while the network's RPC server still holds the pool's events, about seven days.

### Swap from the command line

Keep `scripts/demo` running in another terminal; it provides the relayer. We ran these commands on testnet on 27 December 2026: [deposit](https://stellar.expert/explorer/testnet/tx/d3514884d7ccd4c3c68c29535bd60a0c49fe81f8070cab5a1c957c287147c6c2), [swap](https://stellar.expert/explorer/testnet/tx/621b67c2cd9e497bd212ab734d06cc428628d1ca7f99273bf8e6f12313637d1f).

```sh
stellar keys generate demo --network testnet --fund
(umask 077; stellar keys secret demo > demo.key)
target/release/tacita --wallet ./demo-wallet deposit XLM 50 --account-key demo.key
target/release/tacita --wallet ./demo-wallet swap XLM 15 --into TUSDC --min-out 4 --relayer http://127.0.0.1:8702 --max-fee 0.5
target/release/tacita --wallet ./demo-wallet balance
rm demo.key
```

If the price has moved, lower `--min-out`. Without a relayer, use `--account-key demo.key` for the swap too; the swap is then linked to your account. Use testnet keys only.

### Repeat the full testnet run

This deploys your own copy, then runs every step of the automated run above, including the theft attempt. It overwrites `deployments/testnet.json`.

```sh
rm deployments/testnet.json
scripts/deploy-testnet
for name in user relayer attacker; do stellar keys generate "tacita-$name" --network testnet --fund; done
cargo run --release --package testnet-check -- deployments/testnet.json my-results.json
```

We last ran this on 25 December 2026, for the deployment above.

## Checks

| Command | What it does |
|---|---|
| `scripts/check-circuit` | Tries forged and damaged proofs, tries to extract secrets from proofs, and makes proofs in real Chrome |
| `scripts/check-contracts` | Runs the pool rules against the compiled contracts, including a hostile exchange and hostile tokens |
| `scripts/check-client` | Checks the wallet, encrypted notes, the browser build of the wallet, and the command-line tool against dishonest services |
| `scripts/check-services` | Runs the real relayer, indexer and faucet against a local ledger, including server outages |
| `scripts/check-web` | Runs the web app in a browser with real proofs, including server outages |
| `scripts/check` | Runs all of them |

`scripts/check-client` also needs `wasm-bindgen` 0.2.130 on your `PATH`: `cargo install --locked --version 0.2.130 wasm-bindgen-cli`. There are no unit tests; these scripts are the tests. We last ran all five on 30 December 2026, and every check passed.

## Limits

**Privacy**
- Swaps show the tokens, the amounts and the time, permanently.
- A receiver knows what they were paid. Anyone who gets your viewing key sees everything, but cannot spend.

**Security**
- **No audit.** Reviews were done by AI agents. In the web app, AI agents reviewed the app connections and the signing of the built-in public account. The relayer, indexer, faucet and the rest of the web app have had no separate security review.
- The reviews found no way to steal from the pool. They did find problems in the wallet. These are fixed, and `scripts/check-client` now covers them:
  - A dishonest relayer could refuse a payment, keep it, and submit it after you had paid again. Now at most one attempt can land.
  - The command-line wallet believed a relayer that said a payment had gone through. Now it waits for the pool's own events.
  - An indexer could hide payments. Now the wallet reads the network first and can download everything again.
  - Two refused merges of the same notes made later merges crash.
  - An address did not say which pool it belonged to, so money sent to an old address seemed lost. Now it is refused.
- A flaw in the proof system could let someone take the pool's deposits. The contract cannot be patched in place; a fix means a new pool.

**How hard is it to fake a proof?**
- About **113 bits**, using the bound of ePrint 2026/2056 in the random oracle model, as in the Plonky3 calculator.
- About **101 bits** under the older BCIKS20 bound.
- Against a quantum computer, a rule-of-thumb estimate gives about 57 bits on the first basis and about 50 on the second. This is an estimate, not a proof.
- Basis and parameters: [docs/circuit.md](docs/circuit.md).

**What still uses elliptic curves**
- Stellar account signatures and network consensus. They are not post-quantum, so this project does not make Stellar safe from quantum computers.
- Half of the note encryption. It combines ML-KEM-768, a post-quantum method, with X25519, a curve method.

**Practical**
- The command-line wallet uses only the first RPC server in the list. The web app and the services switch to another when one fails.
- The relayer and faucet have daily and per-minute limits. If a relayer is down, you can submit from your own account, which links the trade to you.
- Testnet only, with one token pair. Testnet can be reset, which would erase the pool.
- The network allows 580M CPU instructions per ledger, so we expect at most two swaps per ledger. We have not tried it.
- If you lose your seed, your notes are lost.

## Post-quantum plan

Tacita is not fully quantum-safe today. The private pool is built from post-quantum parts. The Stellar accounts around it are not.

| Part | Today | Plan |
|---|---|---|
| Spending from the pool | Hash-based proofs, no elliptic curve | Raise the security margin, see step 3 |
| Encrypted notes | ML-KEM-768 and X25519 together | Keep both |
| Public account | Ed25519 key | Step 1 |
| Disposable accounts | Ed25519 keys | Step 2 |
| Stellar network | Ed25519 | [Stellar's own plan](https://stellar.org/blog/foundation-news/stellars-quantum-preparedness-update) |

1. **Public account.** Make it a contract account that needs an ML-DSA-65 and an Ed25519 signature, both from the same seed. Stellar contracts can already check ML-DSA ([CAP-87](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0087.md)). The pool contract already takes contract addresses. Still to build: one contract per user, a way to pay its network fees, and signing in the wallet.
2. **Disposable accounts.** They stay ordinary `G…` accounts, because apps send transactions from them and a contract account cannot do that. Stellar plans post-quantum signers for these accounts in the first quarter of 2027. We will add an ML-DSA key then, and retire the old one.
3. **Stronger proofs.** The quantum estimate is about 50 to 57 bits. We want about 100. We expect that such a proof does not fit in one transaction today, so it needs a smaller proof, a check split over two transactions, or higher network limits. The verifier cannot be replaced, so this means a new pool, and users move their funds.

None of these steps is built into Tacita yet. Each needs a security review first.

## What is new, and what is not

To our knowledge, this is the first private swap on Stellar whose pool proofs use no elliptic curve. We checked public sources again on 1 January 2027. Hackathon entries that are not public could not be checked.

Private pools, private swaps and hash-based proofs on Stellar all existed before. What we did not find is the combination:

| Project | What it already does | What we did not find in it |
|---|---|---|
| [Gloam on Stellar](https://github.com/gloamlabs/gloam-stellar) | **A post-quantum private payment pool on Stellar testnet, before ours.** It also hides amounts, and one proof can pay 25 people. A private payment takes two transactions | A swap on Stellar. Its docs say [private swaps are live](https://www.gloam.trade/docs/private-swaps) on six other networks, including Base and Ethereum |
| [Wisp](https://docs-wisp.veru.fi) | Private swaps on Soroswap, in two transactions, plus vaults and lending, on Stellar testnet | Proofs without elliptic curves |
| [ZKELLA](https://github.com/ZKELLA-org/zkella), [Noni](https://github.com/shalizius/noni), [ozky](https://github.com/xavio2495/ozky) | Private swaps on Stellar | Proofs without elliptic curves |
| [Syzy Shielded](https://github.com/Syzy-Space/stellar-zk) | Private swaps into prediction market tokens, on Stellar testnet | Proofs without elliptic curves |
| [KEM Swap](https://kemswap.finance) | **Private swaps with hash-based proofs**, on an EVM chain | Stellar |
| [ZKfreighter](https://github.com/Blockchain-Oracle/zk-freighter) | A private wallet for XLM and USDC on Stellar testnet and mainnet, with phone apps, a bridge and receipts for auditors | A private swap, connections to other apps, or a main pool without elliptic curves |
| [Stillmine](https://github.com/Blockchain-Oracle/stillmine) | Post-quantum signatures for ordinary Stellar addresses, with swaps, loans and app connections | Privacy: its README says every payment is public |
| [Vineland](https://github.com/Galmanus/vineland-sdk) | Hash-based proofs checked on Stellar, to show group membership without naming the member | A pool that holds and swaps tokens |
| [SPP compliance layer](https://github.com/Galmanus/spp-compliance-layer) | A hash-based proof checked on Stellar, about the history of another private pool | A pool or a swap of its own |
| [Setu](https://github.com/Flamki/setu-stellar-zk) | Private payments on Stellar with receipts an auditor can check | A swap, or proofs without elliptic curves |
| [Dormouse](https://github.com/Haseo97/dormouse-pq) | An experimental hash-based proof checked on Stellar, for account recovery | A pool or a swap |

## Credits

- **[Gloam](https://github.com/gloamlabs/gloam-stellar)** built the earlier post-quantum pool on Stellar and published its measurements. This project uses a different proof system.
- **[Plonky3](https://github.com/Plonky3/Plonky3)** provides the proof system. Our contract verifier follows its verification steps.
- **[Soroswap](https://github.com/soroswap/core)** is the exchange that swaps trade on.
- **[Nethermind's Stellar Private Payments](https://github.com/NethermindEth/stellar-private-payments)** uses the same X-Wing scheme for encrypting notes.
- The [Stellar CLI and Soroban SDK](https://github.com/stellar), and the RustCrypto libraries.

Every commit in this repository was made during the submission period. AI agents wrote and reviewed much of the code and text.

## Licence

Licensed under the [Apache License 2.0](LICENSE).
