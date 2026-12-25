# Threat review

I attacked the design in [PROTOCOL.md](PROTOCOL.md). Fixes are already in that file. "Residual" is what remains.

## Main attacks and fixes

F1-F3 were flaws in my own first draft. F4-F7 are known traps in similar systems that the design avoids.

| # | Attack | Fix now in the protocol |
|---|---|---|
| F1 | **Root flushing.** Deposits need no proof, so spam could push 256 roots through quickly and invalidate everyone's pending proofs | At most one stored root per ledger, plus a minimum deposit |
| F2 | **Epoch collision.** Same note at the same index in a second tree gives the same nullifier, so one note is stuck | `epoch` is a public input and part of `pos` |
| F3 | **Asset leak in transfers.** An in-asset relayer fee reveals the asset | Transfers must have `v_pub`, `fee` and `asset_pub` all zero |
| F4 | **Lost price improvement.** Proving the output amount in advance leaves any surplus with someone else | Contract completes the note with the measured amount |
| F5 | **Stolen swap output.** A relayer swaps in its own output note | `inner_out` is part of `ctx` |
| F6 | **Wallet-derived seed.** A seed made from an Ed25519 signature falls once that key is recovered by a quantum computer | Independent random seed |
| F7 | **Sender clawback.** A sender who knows the note secret can spend it | Recipient-only `ask` and `nk` |

## Funds

| Threat | Defence | Residual |
|---|---|---|
| Double spend | Persistent nullifier set, checked before any external call | None known |
| Nullifier malleability | One valid `nf` per leaf; non-canonical field values rejected; path bits forced boolean; `pos` built from those same bits | A missing check here is fatal. Needs negative vectors |
| Expired nullifier entry | Persistent storage only; archived entries must be restored, not recreated | Restore fees |
| Leaf confused with tree node | Different tags, fixed depth | None known |
| Faerie gold (two payments, only one spendable) | `nf` includes position, so both are spendable | A sender can still send an undecryptable note; it counts as unpaid |
| Value overflow | 64-bit checks on every value entering the tree; at most three terms | None known |
| Asset confusion | One `asset` across all notes in SPEND; append-only asset list | None known |
| Replay on another pool or network | Network ID, pool address and circuit digest in `ctx`, rebuilt by the contract | None known |
| Replay on the same pool | Nullifier | None known |
| Withdraw proof reused as swap | `op` in `ctx` | None known |
| Unlimited minting after a proof or Poseidon break | `held[asset]` limits withdrawals to what was deposited | **Attacker could still drain all deposits.** Cap deposits |
| Backdoored verifier or admin | No verifier replacement, no fund movement, withdrawals cannot be paused | Bugs cannot be patched in place |

## Front-running and relayers

- **Copied transaction:** the relayer address is bound and must authorize. A copier cannot collect the fee or redirect funds.
- **Copied `inner` in a deposit:** the copier gives the victim money.
- **Proof-part interference:** parts are keyed by uploader and hash. A stranger cannot overwrite them.
- **Receipt mode:** anyone may help verify, but only the bound relayer can settle, and only the exact statement. A receipt is consumed once and `expiry` still applies.
- **Malicious relayer:** can refuse, delay until expiry, log IP addresses and learn an intent early. It cannot steal or edit.
- **Retry linkage:** a second attempt shows the same `nf`, so the attempts are linkable to each other.
- **Relayer drain:** users can submit failing work. The relayer must simulate first and rate-limit.

## Swaps

| Threat | Defence | Residual |
|---|---|---|
| Sandwich or bad price | `min_out` bound in the proof, short expiry | Loss up to the chosen slippage. Receipt mode exposes the intent earlier |
| Malicious adapter or venue | Allow-list, exact balance checks on both assets, no stored funds | An allowed venue can still give the worst permitted price |
| Re-entry during the trade | Nullifier stored first; host re-entry protection [A6] | Test it |
| **Amount leakage** | None in the protocol: pair, input, output and time are public | Permanent |
| **Deposit-swap-withdraw matching** | Client suggests round amounts and warns on unique ones; change stays hidden | Strong. Depositing 1,234.567 and swapping 1,234.567 identifies the user |
| Timing correlation | Client suggests waiting for unrelated activity | Strong in a quiet pool |

The honest description is "hides who traded, not what was traded".

## Anonymity set

- The set for a public spend is notes **of that asset**, not every leaf.
- Zero-value outputs add leaves but no privacy.
- A new testnet pool has almost no real users. The demo shows the mechanism, not real-world anonymity.
- The UI should show the count of deposits per asset, labelled as an upper bound.
- Output positions are public. Spending a swap output soon after, for the same amount, links it.

## Issuers and tokens

- A freeze stops the pool moving that asset. All its holders are stuck.
- A clawback creates a shortfall. **Early withdrawers get paid and late ones do not.** This cannot be fixed by the protocol.
- Flags can change later unless the issuer has made them immutable. Check before listing.
- A recipient without a trustline, or frozen, makes the withdrawal revert. The note survives.
- Exchanges that need a memo may not credit a withdrawal. The UI must warn.
- Fee-on-transfer or rebasing tokens must not be listed.

## Encrypted notes

| Threat | Defence | Residual |
|---|---|---|
| Garbage or mismatched envelope | Recompute `cm`; ignore silently | Sender's funds are lost, recipient unpaid |
| Parser crash or memo injection | Fixed length, strict parse, memo shown as plain text | Implementation risk |
| Spam | Each output needs a paid spend | Scan cost grows for everyone |
| Reaction or timing leak (known from [Zcash and Monero](https://www.usenix.org/conference/usenixsecurity20/presentation/tramer)) | Never report decrypt failures; scanner does not reply to peers | Archiver sees download patterns if clients fetch selectively |
| Swapped recipient key | `id` commits to `pk` and `ek` | A tampered `id` in chat or email still wins |
| Store now, decrypt later | X-Wing needs both ML-KEM and X25519 to fall | If both fall, all past payments open |

A KEM break exposes privacy. It does not allow theft, because spending needs `ask`.

## Proof pitfalls

**Fiat-Shamir**
- Absorb the circuit digest, all parameters, every public input and every prover message, in order, before the challenge that depends on it.
- Reject non-canonical fields, trailing bytes, wrong lengths, and unsorted or repeated query indices.
- Use one transcript implementation for prover and verifier, with a fixed domain string.
- **State 100-bit proofs as 100 classical bits.** A square-root quantum speedup leaves roughly 2^50 work. That is not equal to ML-KEM-768's category 3.

**Zero knowledge**
- A valid proof does not show that it hides anything. RougeChain and Ligero's earlier version both hit this.
- Masks must cover sumcheck messages, claimed evaluations and opened columns, not only the commitment.
- Never open one commitment twice. Any retry needs fresh masks and salts.
- Bad randomness leaks the witness. Mix system randomness with a hash of the seed and witness.
- Proof files, timings and logs must not contain witness data. Proving stays on the user's device.

**Implementation**
- The main risk is a missing constraint or verifier check, not the mathematics. A few days is not enough for assurance.
- Check for each constraint that breaking it makes the proof fail.

## What is not post-quantum

| Part | Consequence of a quantum attacker |
|---|---|
| Ed25519 Stellar accounts: depositors, recipients, relayer | Public balances stolen before deposit or after withdrawal |
| Admin and asset-issuer keys | Fake issuance, freeze, clawback, bad listings |
| Validator signatures and consensus | Ledger history could be attacked, including nullifiers |
| TLS, peer network, RPC | Metadata exposed; not checked for PQ key exchange |
| X25519 half of X-Wing | None alone |
| DEX and token contracts | Depend on their own keys |

Hash and lattice parts are **believed** to resist quantum attack. Stellar's own [plan](https://stellar.org/blog/foundation-news/introducing-the-quantum-preparedness-plan) covers the account layer later. An orbit-vault account could sign deposits with ML-DSA, but consensus stays classical.

## Claims

| Must not say | May say, if demonstrated |
|---|---|
| Quantum-proof, quantum-safe Stellar | Pool proofs use hashes, with no pairing or curve assumption |
| First post-quantum pool | The dated, narrowed claim in [PRIOR_ART.md](PRIOR_ART.md) |
| 128-bit post-quantum security | The measured profile, with classical and estimated quantum figures |
| Anonymous, untraceable | Hides the owner within the pool's set for that asset |
| Private amounts in swaps | Transfer amounts are hidden; swap amounts are public |
| Audited, production-ready | Unaudited testnet prototype |
| Compliant | Has optional screening and disclosure features |
