# Demo video script

**Length:** about 2 minutes 30 seconds. We found no required length, and the video appears to be optional for this event. Check the [official rules](https://dorahacks.io/hackathon/stellar-hacks-full-orbit/rules) before recording.

**One idea:** a real private swap works, and a stolen copy of its proof does not.

Labels such as T5 and T6 refer to the table in the [testnet record](../README.md#testnet-record). Addresses, hashes and amounts live only there, so this script stays valid after a redeploy.

## Before recording

- TODO(coordinator): the command that starts the web app, relayer and indexer, and the live link.
- Use a fresh wallet with test money, and make the deposit before recording. Wait for one more ledger to close, about five seconds.
- Open the explorer pages for T5 and T6 in two tabs, side by side. Expand the call in both, so `inner_out` and `proof` are visible.
- Run the terminal commands from "Check it yourself" once, so you know they still work.
- Never show a seed, a passphrase or a key file. Hide bookmarks, account names and notifications.
- Keep the caption **"Testnet. Unaudited prototype."** on screen for the whole video.

## Shots

### 1. The problem (0:00 to 0:15)

**Screen:** any public Stellar account page on the explorer, with its list of trades. Use one of our test accounts, not a stranger's.

> "On Stellar, everyone can watch your account. One trade shows your balance, your history and what you do next. If you run a business, your competitors can watch too."

### 2. What it does (0:15 to 0:30)

**Screen:** the app's home page. TODO(coordinator): screen name.

> "This is a private swap. The trade itself is public. The person behind it is not. It runs today on Stellar testnet, and it has not been audited."

### 3. Say what is public first (0:30 to 0:50)

**Screen:** the swap form, filled in. Then the panel that lists what becomes public. TODO(coordinator): confirm that this panel exists.

> "Before I sign, the app tells me what everyone will see: both tokens, both amounts and the time. What they will not see is that it was me, which deposit paid for it, or how much I have left."

### 4. The proof and the swap (0:50 to 1:15)

**Screen:** press swap. Keep the proving step in one uncut take, with the timer visible. Then show the finished swap.

> "My browser is now making a proof that I own the money. My keys stay on this device. The proof is built from hash functions, with no elliptic curve. The relayer sends it, a contract checks it, and the pool trades on Soroswap. All of that is one transaction."

If the web app is not ready, show T6 on the explorer. Say: "This swap is from our automated test run, with test accounts." Do not say that its proof was made in a browser.

### 5. Look at it from outside (1:15 to 1:35)

**Screen:** the explorer page of the swap you just made. Point to the source account, then to the pool, then to the amounts.

> "Here is what the world sees. The sender is the relayer. The seller is the pool. The amounts are here, in the open. My account is nowhere on this page."

Check the last sentence against the real page before you record it.

### 6. The theft attempt (1:35 to 2:05)

**Screen:** T5 on the left, T6 on the right. Point to **Failed** and **Successful**. Highlight `proof`, which is the same. Highlight `inner_out`, which is different.

> "But the relayer saw my order first. Could it keep my proof and put its own name on the tokens? We tried it, on chain, in a test run with our own accounts. Same proof. One field changed: who receives the tokens. The contract refused it. Two ledgers later, the original order went through with that same proof. The failed theft spent nothing of the owner's."

**Caption:** "Recorded test run, 25 December 2026. Our own test accounts. The thief's note is a placeholder value." Change the date and "two ledgers later" if the record changes.

### 7. Limits and close (2:05 to 2:30)

**Screen:** the public and hidden table from the README, then the repository link.

> "Know the limits. Swap amounts are public. A small pool gives little cover. Stellar's own signatures still use elliptic curves. Gloam built a post-quantum payment pool on Stellar before us. To our knowledge, this is the first private swap here whose pool proofs use no elliptic curve. The code is public, and every transaction you saw can be checked."

Recheck the "to our knowledge" sentence on the day you record. If it no longer holds, cut it.

## Check it yourself

### In the explorer

Open T5 and T6 from the [testnet record](../README.md#testnet-record).

| Look at | T5, the theft attempt | T6, the real swap |
|---|---|---|
| Status | Failed | Successful |
| Function called | `swap` on the pool | `swap` on the pool |
| `proof` | Same bytes | Same bytes |
| `nullifiers`, the one-time markers | Same | Same |
| `inner_out`, who gets the bought tokens | Replaced: `AQEBAQEB…`, which is the byte `01` repeated | The owner's real value |
| Token movements | None | From the pool to Soroswap, and the bought tokens back to the pool |
| Source account | Test relayer | Test relayer |

In T6, look for the depositor's account from T1. It does not appear in the transaction. That is the privacy this project gives. In T3, look for a token or an amount. There is none.

What the explorer **cannot** show you: that the hidden parts are truly hidden. For that, read [the circuit](circuit.md) and run the checks in the README.

### In the terminal

You need Stellar CLI and `jq`. Copy the full hashes of T5 and T6 from the [record](../README.md#testnet-record). These commands only read.

```sh
THEFT=<hash of T5>
SWAP=<hash of T6>
```

The result of the theft attempt contains `tx_failed`:

```sh
stellar tx fetch result --hash "$THEFT" --network testnet
```

Both transactions carry the same proof, so both lines print the same checksum:

```sh
for hash in "$THEFT" "$SWAP"; do
  stellar tx fetch --hash "$hash" --network testnet |
    jq -r '.tx.tx.operations[0].body.invoke_host_function.host_function.invoke_contract.args[0].map[] | select(.key.symbol == "proof").val.bytes' |
    shasum -a 256
done
```

The new owner differs:

```sh
for hash in "$THEFT" "$SWAP"; do
  stellar tx fetch --hash "$hash" --network testnet |
    jq -r '.tx.tx.operations[0].body.invoke_host_function.host_function.invoke_contract.args[1].map[] | select(.key.symbol == "inner_out").val.bytes'
done
```

The reason for the failure is error 8 from the verifier, which the pool reports as 15, `ProofRejected`:

```sh
stellar tx fetch events --hash "$THEFT" --network testnet |
  jq -c '[.diagnostic_events[].event | {contract: .contract_id, error: (.body.v0.topics[1].error.contract? // empty)}] | unique'
```

**These commands stop working about seven days after the transaction,** because the public RPC server keeps only that much history. Explorer pages should last longer, but a testnet reset removes them too. Record the terminal output while it is available.

## Do not say

| Do not say | Say |
|---|---|
| "Anonymous" or "untraceable" | "It hides who traded, among the people in the pool" |
| "Private amounts" for a swap | "Swap amounts are public" |
| Anything that calls Stellar or this project safe from quantum computers | "The pool proofs use no elliptic curve" |
| That nobody built a post-quantum pool here before us | "Gloam built one before us" |
| "Audited" or "reviewed by experts" | "Unaudited. Reviewed internally by AI agents" |
| "Real users made these trades" | "These come from our test run" |
| "Someone tried to rob us" | "We attacked it ourselves, to test it" |
