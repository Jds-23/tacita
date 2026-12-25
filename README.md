# Tacita

**Private token swaps on Stellar testnet.** You trade on a public exchange, and the public record does not say who traded.

> **Unaudited testnet prototype. Do not use it with real funds.** A swap hides who traded. It does not hide the assets, the amounts or the time.

- **The problem.** On a public ledger, one trade from your account shows everyone your balance, your history and your next move.
- **What this does.** You put tokens into a shared pool once. After that, the pool trades for you. Observers see that *someone* in the pool traded, and at what price.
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

Three things can still give you away:

- **Matching amounts.** If you deposit an unusual amount and then swap exactly that amount, the two are easy to link.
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

More detail: [SPEC.md](SPEC.md), [docs/circuit.md](docs/circuit.md), [docs/contracts.md](docs/contracts.md), [docs/api.md](docs/api.md).

<!-- BEGIN TESTNET RECORD: the only place with addresses, hashes and per-transaction numbers. Replace as one block after a redeploy. -->
## Testnet record

TODO(coordinator): replace this whole section after the next deployment. Sources: [deployments/testnet.json](deployments/testnet.json) and [handoff/testnet-real-results.json](handoff/testnet-real-results.json).

**These transactions came from an automated test run on 25 December 2026, using our own test accounts.** They are not trades by real users. The proofs in them were made by the native prover, not in a browser.

This deployment predates the rename to Tacita and uses the old protocol labels, so a wallet built from the current source cannot spend from it.

### Contracts

| Contract | Address |
|---|---|
| Pool | [`CB45UEWLR7EHETDRQO7QUH666KEIEFISMRDRNVM4JKTHYQBF62NHQBYP`](https://stellar.expert/explorer/testnet/contract/CB45UEWLR7EHETDRQO7QUH666KEIEFISMRDRNVM4JKTHYQBF62NHQBYP) |
| Verifier | [`CAO3TZDKULIGWGBQF3AT5R2S6A26D3DUJLGPLTZEDYFBGV3QGY3EAFFH`](https://stellar.expert/explorer/testnet/contract/CAO3TZDKULIGWGBQF3AT5R2S6A26D3DUJLGPLTZEDYFBGV3QGY3EAFFH) |
| Soroswap adapter | [`CDIIHQ2JAMME5WAWQBOD3GFPTKGUO6GAPEVEDFBJTKOYTQWUBIUYYEII`](https://stellar.expert/explorer/testnet/contract/CDIIHQ2JAMME5WAWQBOD3GFPTKGUO6GAPEVEDFBJTKOYTQWUBIUYYEII) |

The code hash of each contract on chain equals the one in `deployments/testnet.json`. TUSDC is our own test token, not Circle's USDC. We also funded the Soroswap pair it trades on.

### Transactions

| Label | What happened | Result | Transaction |
|---|---|---|---|
| T1 | Deposit of 50 XLM | Success | [`d7709d78…`](https://stellar.expert/explorer/testnet/tx/d7709d788aa7cf164dd1b0d60cec669b01286908e000ad91fb88f5bf84b749b7) |
| T2 | Second deposit of 50 XLM | Success | [`cc6424be…`](https://stellar.expert/explorer/testnet/tx/cc6424be351ae88b3036b179079475a36300fc3913a68bcdb5fba3fff3918b02) |
| T3 | Private transfer; token and amount are not shown | Success | [`2cfd7cd6…`](https://stellar.expert/explorer/testnet/tx/2cfd7cd6eb92eed9022633d410bccce725a08e274df4c566c2549f924a3452eb) |
| T4 | Withdrawal of 10 XLM, 0.1 of it as fee | Success | [`650df5e9…`](https://stellar.expert/explorer/testnet/tx/650df5e99756d92e2c8890c830412dae0c0221f9cbcab0726d4206e1f4aaaed6) |
| T5 | **Theft attempt:** the proof of T6, with the new owner replaced | **Failed, as intended** | [`5d68508f…`](https://stellar.expert/explorer/testnet/tx/5d68508f2a32809cca5deeebf78909edb20d6bb48fb31fe6ca7a83af1b51c3f2) |
| T6 | **Private swap:** 15 XLM out, 0.1 of it as fee, 5.8431427 TUSDC bought | Success | [`596cc82a…`](https://stellar.expert/explorer/testnet/tx/596cc82a8eba7c07dc2267646d35bdfba2de200ede3823e8c599cc8ac36bb6bc) |
| T7 | An ordinary trade that moved the price | Success | [`e080025a…`](https://stellar.expert/explorer/testnet/tx/e080025aa1860dd8bc825a9f2db6a90c2207ef3f1b65a3bb859c00c957f6bd9f) |
| T8 | Private swap prepared before T7: 10 XLM out, 3.8481312 TUSDC bought instead of 3.8633496 | Success | [`6414a6ab…`](https://stellar.expert/explorer/testnet/tx/6414a6ab931dc1555e24f20f205e1f9351b2d7b75f3af526487135e55ac04c48) |

**About T5.** It plays a dishonest relayer. It was sent from the test's relayer account, and the thief's note is a placeholder value (32 bytes of `01`). T5 and T6 carry the same proof, byte for byte. T5 was processed first and failed; T6 came two ledgers later and worked. The verifier rejected T5 with error 8, which the pool reports as error 15, `ProofRejected`.

### Measured on testnet

| Step | CPU instructions (limit 400M) | Transaction size (limit 132,096 B) | Fee |
|---|---|---|---|
| Swap (T6) | 248.1M | 85,284 B | 0.148 XLM |
| Swap after a price move (T8) | 247.0M | 85,404 B | 0.120 XLM |
| Private transfer (T3) | 239.3M | 84,616 B | 0.118 XLM |
| Withdrawal (T4) | 242.4M | 85,052 B | 0.118 XLM |
| First deposit (T1) | 21.9M | 1,384 B | 0.393 XLM |
| Second deposit (T2) | 22.1M | 1,384 B | 0.025 XLM |

Most of each fee is storage rent, which changes with network conditions. The first deposit also paid to create new storage.

| Off chain | Measured | Where |
|---|---|---|
| Making a proof in the browser | 0.41 to 0.54 s | Chrome 139 on an Apple silicon Mac, in a Web Worker |
| Proof size | 80.1 to 83.0 KB | Browser, native and testnet runs |
| Checking one proof | 213.9M to 215.5M CPU instructions | Local contract host |
| Verifier contract size | 124,196 B (limit 131,072 B) | Build |

<!-- END TESTNET RECORD -->

## Status

| Part | State |
|---|---|
| Pool, verifier and adapter contracts | Working on testnet with real proofs |
| Prover, native and browser | Working. The browser check makes proofs in Chrome and the compiled verifier accepts them in a local contract host |
| Command-line wallet | Builds and syncs with the testnet pool. It has not yet sent a testnet transaction |
| Relayer and indexer | In progress on another branch. TODO(coordinator): update when merged |
| Web app | In progress on another branch. TODO(coordinator): update when merged, and add the live link |

**Test stand-ins.** `contracts/stub-verifier` accepts fake proofs and exists only for local checks. The deployment script refuses to deploy it. Files named `testnet-stub-*` in `handoff/` are from an early trial with that stub and are not evidence of a working pool.

## How to run

You need a recent stable Rust, [Stellar CLI](https://developers.stellar.org/docs/tools/cli) 30, Node, Bun, `jq`, `rg` (ripgrep) and Google Chrome. We used Rust 1.100.1, Stellar CLI 30.0.1, Node 23.11.1 and Bun 1.2.21 on macOS.

```sh
rustup target add wasm32v1-none wasm32-unknown-unknown
```

### Start the demo

TODO(coordinator): one command that starts the web app, relayer and indexer, with any environment variables.

### Look at the live pool from the command line

This creates an empty wallet, downloads the pool's events and checks them against the state on chain. It sends no transaction. You choose a passphrase when asked.

```sh
cargo build --release --package cli
target/release/tacita --wallet ./demo-wallet init
target/release/tacita --wallet ./demo-wallet sync
```

Without an indexer, `sync` works only while the network's RPC server still holds the pool's events, about seven days.

### Swap from the command line

TODO(coordinator): confirm these commands on testnet with the relayer; so far only `init`, `sync`, `balance`, `history` and `address` were run against testnet.

```sh
stellar keys generate demo --network testnet --fund
(umask 077; stellar keys secret demo > demo.key)
target/release/tacita --wallet ./demo-wallet deposit XLM 50 --account-key demo.key
target/release/tacita --wallet ./demo-wallet swap XLM 15 --into TUSDC --min-out 5 --account-key demo.key
target/release/tacita --wallet ./demo-wallet balance
rm demo.key
```

Here your own account submits the swap, so the swap is linked to you. For privacy, replace `--account-key` in the swap with `--relayer <URL> --max-fee <amount>`. Use testnet keys only.

### Repeat the full testnet run

This deploys your own copy, then runs every step in the table above, including the theft attempt. It overwrites `deployments/testnet.json`.

```sh
rm deployments/testnet.json
scripts/deploy-testnet
for name in user relayer attacker; do stellar keys generate "tacita-$name" --network testnet --fund; done
cargo run --release --package testnet-check -- deployments/testnet.json my-results.json
```

TODO(coordinator): confirm from a fresh clone after the redeploy.

## Checks

| Command | What it does |
|---|---|
| `scripts/check-circuit` | Tries forged and damaged proofs, tries to extract secrets from proofs, and makes proofs in real Chrome |
| `scripts/check-contracts` | Runs the pool rules against the compiled contracts, including a hostile exchange and hostile tokens |
| `scripts/check-client` | Checks the wallet, encrypted notes, the browser build of the wallet and the command-line tool |
| `scripts/check` | Runs all of them |

`scripts/check-client` also needs `wasm-bindgen` 0.2.130 on your `PATH`: `cargo install --locked --version 0.2.130 wasm-bindgen-cli`. There are no unit tests; these scripts are the tests. TODO(coordinator): add `scripts/check-services` when merged, and the date of the last full pass.

## Limits

**Privacy**
- Swaps show the tokens, the amounts and the time, permanently.
- A receiver knows what they were paid. Anyone who gets your viewing key sees everything, but cannot spend.

**Security**
- **No audit.** The reviews in [`review/`](review) are internal reviews done by AI agents. They are not an audit.
- They found no way to steal from the deployed pool. They did find problems in the wallet. The most serious: a dishonest relayer can refuse a payment, keep it, and submit it later, after you have paid again another way. TODO(coordinator): list which findings are fixed after the redeploy.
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
- Testnet only, with one token pair. Testnet can be reset, which would erase the pool.
- The network allows 580M CPU instructions per ledger, so we expect at most two swaps per ledger. We have not tried it.
- If you lose your seed, your notes are lost.

## What is new, and what is not

To our knowledge, this is the first private swap on Stellar whose pool proofs use no elliptic curve. We checked public sources on 25 December 2026. Hackathon entries that are not public could not be checked.

Private pools, private swaps and hash-based proofs on Stellar all existed before. What we did not find is the combination:

| Project | What it already does | What we did not find in it |
|---|---|---|
| [Gloam on Stellar](https://github.com/gloamlabs/gloam-stellar) | **A post-quantum private payment pool on Stellar testnet, before ours** | A swap on Stellar. [Gloam](https://github.com/gloamlabs/gloam) has private-swap code for other chains |
| [ZKELLA](https://github.com/ZKELLA-org/zkella), [Noni](https://github.com/shalizius/noni), [ozky](https://github.com/xavio2495/ozky) | Private swaps on Stellar | Proofs without elliptic curves |
| [Vineland](https://github.com/Galmanus/vineland-sdk) | Hash-based proofs checked on Stellar, to show group membership without naming the member | A pool that holds and swaps tokens |
| [Dormouse](https://github.com/Haseo97/dormouse-pq) | An experimental hash-based proof checked on Stellar, for account recovery | A pool or a swap |

## Credits

- **[Gloam](https://github.com/gloamlabs/gloam-stellar)** built the earlier post-quantum pool on Stellar and published its measurements. This project uses a different proof system.
- **[Plonky3](https://github.com/Plonky3/Plonky3)** provides the proof system. Our contract verifier follows its verification steps.
- **[Soroswap](https://github.com/soroswap/core)** is the exchange that swaps trade on.
- **[Nethermind's Stellar Private Payments](https://github.com/NethermindEth/stellar-private-payments)** uses the same X-Wing scheme for encrypting notes.
- The [Stellar CLI and Soroban SDK](https://github.com/stellar), and the RustCrypto libraries.

Every commit in this repository was made during the submission period. AI agents wrote and reviewed much of the code and text. TODO(coordinator): confirm both sentences with the owner.

## Licence

Licensed under the [Apache License 2.0](LICENSE).
