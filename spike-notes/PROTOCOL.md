# Protocol: post-quantum shielded pool with private swaps

Status: design only, nothing implemented. **[A#]** marks an unverified assumption, listed in section 15. **[E]** marks my estimate.

## 1. Summary

- A multi-asset note pool. Hash commitments, hash nullifiers, one append-only Merkle tree.
- **One proof relation, SPEND** (1 note in, 2 notes out, optional public amount). Transfer, withdraw and swap all use it.
- **Deposits and swap outputs need no proof.** The amount is public, so the contract finishes the commitment itself.
- A swap spends a note, trades on a public DEX and creates the output note in **one atomic transaction**.
- Proofs use hashes and a finite field only. Notes are encrypted with X-Wing (ML-KEM-768 + X25519).

**What a swap hides:** which note paid, who owns it, the change, and who owns the output. **What it shows:** both assets, both amounts, the time, the venue and the output's leaf position.

## 2. Primitives

| Purpose | Choice | Reason |
|---|---|---|
| Field `F` | BN254 scalar field, order `r` | Used only as a prime field, no curve. Host arithmetic and Poseidon exist ([CAP-75](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0075.md)) |
| In-circuit hash | Poseidon (original), x^5, 8 full rounds, 56 or 57 partial | Host permutation and Circom circuits exist |
| Everything else | Keccak-256 for transcript, proof trees and context; SHA-256 for HKDF | Host functions, mature |
| Proof | Transparent hash-based ZK proof of R1CS, unique-decoding parameters | Section 9 |
| Note encryption | HPKE base mode ([RFC 9180](https://www.rfc-editor.org/rfc/rfc9180)), X-Wing, HKDF-SHA256, ChaCha20-Poly1305 | Same suite as Nethermind's pool; a lattice break alone does not expose notes |

`P(TAG; x1..xn)` is the Poseidon permutation of width `n+1` with `TAG` in the capacity element, returning one element. Tags are distinct constants `Keccak("spq/v1/" || name)` with the top 3 bits cleared. Contract, circuit and client must match on shared test vectors.

`K(x)` is Keccak-256 with the top 3 bits cleared, so it is below `r`. Every field element on the wire is 32 bytes big-endian and **rejected if it is not below `r`**.

## 3. Keys

```
seed (32 random bytes, never derived from a Stellar key or wallet signature)
 |- ask   spend key          HKDF -> 64 bytes mod r
 |- nk    nullifier key      HKDF -> 64 bytes mod r
 |- rk    note-randomness key, 32 bytes
 |- dk    X-Wing decapsulation seed

ak = P(AK; ask)        pk = P(PK; ak, nk)        address = (pk, ek)
```

| Holder has | Can do |
|---|---|
| `ask` + `nk` | Spend |
| Incoming key: `dk`, `pk` | Read received payments, not spends |
| Full viewing key: `ak`, `nk`, `dk`, `rk` | See all received notes, spends, change and swaps. Cannot spend |

- **Spend authority** is knowledge of `ask` inside the proof. The proof commits to the whole action through `ctx`, so no separate signature is needed.
- The sender of a note never learns `ask` or `nk`, so cannot spend it or spot when it is spent.
- HKDF salt contains the network ID and pool address, so keys differ per pool.
- Viewing keys are permanent. They cannot be revoked or limited to a date range.

**Addresses.** `ek` is 1,216 bytes, too long to type. Share `id = SHA-256("spq/addr" || pk || ek)` and look up `(pk, ek)` in a registry contract or on any server; the client must check the hash.

## 4. Notes

```
note  = (asset, value, pk, rcm)          rcm random in F, value below 2^64
inner = P(INNER; pk, rcm)
cm    = P(CM; inner, asset, value)
nf    = P(NF; nk, cm, pos)               pos = epoch * 2^20 + leaf index
```

- `inner` hides the owner and can be published before the value is known. This enables proof-free deposits and swap outputs.
- `asset` is an index into an append-only on-chain list. Index 0 is reserved. An index is never reassigned.
- Binding `pos` gives every leaf its own nullifier, even if two notes are identical.
- 64-bit values cover classic Stellar amounts. A token whose amounts can exceed this must not be listed.

## 5. Tree and roots

- Depth 20, 1,048,576 leaves per epoch. Node: `P(NODE; left, right)`. Empty leaf is 0. The leaf tag and node tag differ.
- When an epoch is full, a new tree starts. The epoch is a public input and part of `pos`.
- One persistent entry holds the frontier, next index, epoch and the last 256 roots with their epochs.
- **At most one root is stored per ledger.** Later insertions in the same ledger overwrite it. Cheap deposits therefore cannot flush honest users' roots in less than 256 ledgers, about 20 minutes at 5 seconds per ledger.

## 6. SPEND relation

**Public inputs, in order**

| # | Name | Meaning |
|---|---|---|
| 1 | `root` | Tree root |
| 2 | `epoch` | Epoch of that root |
| 3 | `nf` | Nullifier |
| 4 | `cm0` | Output note |
| 5 | `cm1` | Output note |
| 6 | `v_pub` | Amount leaving the shielded set, including the relayer fee |
| 7 | `asset_pub` | Asset, or 0 when `v_pub = 0` |
| 8 | `ctx` | Hash of the action, section 7 |

**Private inputs:** `ask, nk, rcm, asset, v, bits[20], siblings[20]`, and `pk_i, rcm_i, v_i` for `i = 0, 1`.

**Constraints**

1. `ak = P(AK; ask)` and `pk = P(PK; ak, nk)`.
2. `cm = P(CM; P(INNER; pk, rcm), asset, v)`.
3. Each `bits[j]` is 0 or 1. The path from `cm` with `bits` and `siblings` ends at `root`.
4. `nf = P(NF; nk, cm, epoch * 2^20 + sum(bits[j] * 2^j))`.
5. `cm_i = P(CM; P(INNER; pk_i, rcm_i), asset, v_i)` for both outputs. **Same `asset` as the input.**
6. `v_0` and `v_1` each decompose into 64 boolean bits.
7. `v = v_0 + v_1 + v_pub`.
8. `v_pub * (asset - asset_pub) = 0`.
9. `ctx * ctx = ctx_sq`, so `ctx` appears in a constraint as well as in the transcript.

**Checked by the contract, not the circuit:** `v_pub` below 2^64; `asset_pub` is listed if `v_pub > 0` and is 0 otherwise; `epoch` below 2^32; every public input is canonical.

**Why conservation is sound.** Every value in the tree is below 2^64: outputs by constraint 6, deposits and swap outputs by contract check. The right side of 7 is below 3 * 2^64, far below `r`, so nothing wraps.

**No dummy inputs.** The single input is always a real leaf, which removes the usual "skip the Merkle check" flag. An unused output is a zero-value note to oneself.

**Size [E]:** about 7,300 constraints with Poseidon at depth 20. Gloam's two larger circuits (5,491 and 6,270) fit a 2^13-row layout; ours should fit the same one, so similar cost is plausible but **not measured [A1]**.

**Stretch: JOIN**, 2 notes in, 1 out, about 12,400 constraints [E]. It needs a 2^14 layout. Without it, a user cannot merge notes and a swap is limited to one note's value. Its two nullifiers must be checked as distinct.

## 7. Action binding

```
ctx = K( XDR( "spq/ctx/v1", network_id, pool_address, circuit_digest,
              op, expiry_ledger, relayer, fee, body ) )
```

| `op` | `body` |
|---|---|
| transfer | `SHA-256(envelope0), SHA-256(envelope1)` |
| withdraw | `recipient` |
| swap | `adapter, venue, path, asset_out, min_out, inner_out` |

The contract rebuilds `ctx` from its own network ID, its own address and the call arguments. It never accepts `ctx` from the caller. XDR gives an unambiguous encoding.

## 8. Operations

All state changes happen in one transaction. A failure reverts everything, including the nullifier.

**Deposit** `(from, asset, amount, inner)`, no proof
1. `from` authorizes. Asset is open, `amount` is at least the minimum and below 2^64.
2. Pull tokens; the pool's balance must rise by exactly `amount`. `held[asset] += amount`.
3. Append `P(CM; inner, asset, amount)`.

`inner` is not proven. A malformed one harms only the depositor. Wallets deposit to themselves with `rcm = HKDF(rk, "deposit" || counter)`, then send privately to others.

**Common spend checks:** not expired, `relayer` authorizes, root known for that epoch, `nf` unused, `ctx` rebuilt, proof valid. Then store `nf` and append `cm0, cm1`.

**Transfer.** `v_pub = 0`, `asset_pub = 0`, `fee = 0`. Nothing about the asset or amount is visible. The client randomizes output order. A relayer must be paid some other way, because an in-asset fee would reveal the asset.

**Withdraw.** `recipient` gets `v_pub - fee`, relayer gets `fee`. Require `fee < v_pub` and `held[asset] >= v_pub`. The recipient must not be the pool.

**Swap**
1. Common checks. Require `asset_out` listed and different from `asset_pub`, `min_out > 0`, and an allow-listed adapter and venue.
2. Pay `fee` to the relayer. Let `sold = v_pub - fee`.
3. Record pool balances of both assets. Send `sold` to the adapter and call it.
4. The adapter trades on the venue and sends all output to the pool. It holds no funds between calls.
5. Require: the sold asset fell by exactly `sold`; `got`, the rise in the bought asset, is at least `min_out` and below 2^64.
6. Update `held` for both assets. Append `P(CM; inner_out, asset_out, got)`.

The user receives **all** of `got`, including any price improvement. No refund path is needed because failure reverts. This partial-commitment pattern is established: Starknet's pool calls it an [open note](https://docs.avnu.fi/docs/privacy/private-swap.md).

## 9. Proof system

**Recommendation:** Spartan-style sumchecks plus a Ligero-style masked commitment over `F` with Keccak, in the unique-decoding regime. It is the only candidate with published Soroban numbers. The `altproof` measurement decides; the relation above does not depend on this choice.

Gloam's MIT-licensed implementation is the fastest route and must be credited. Using it means depending on a direct competitor's unaudited code.

| Profile | Classical bits | Rough quantum work [A2] | Proof size [E] |
|---|---|---|---|
| P100 (Gloam's level) | about 100 | about 2^50 | about 151 KB |
| **P128 (target)** | 128 | about 2^64 | about 194 KB |
| P160 | 160 | about 2^80 | about 243 KB |

The size model reproduces Gloam's published size to within 1%. The quantum column assumes a Grover-style square-root speedup on Fiat-Shamir grinding. A forged proof mints money, so this column matters more than the ML-KEM level.

**P128 may not fit in one transaction.** P100 already uses about 311-316M of the [400M CPU limit](https://developers.stellar.org/docs/networks/resource-limits-fees) in Gloam's build. Plan for split verification.

Do not use "up to capacity" soundness conjectures. Results from late 2025 disproved the strongest forms (known to me from search results, papers not read).

**Upload.** A transaction is limited to 132,096 bytes. Parts of at most 64,000 bytes go to temporary storage under `(uploader, SHA-256(proof), index)`. The final call reassembles and checks the hash.

**Receipt mode, for proofs that need several transactions**
1. `verify` calls check the proof and store a receipt under `SHA-256(circuit_digest || public inputs)`.
2. `settle` rebuilds the public inputs, consumes the receipt, and runs the normal operation.

The spend, trade and new note are **still atomic in `settle`**. Only proof checking happens earlier. The costs are more fees and an earlier view of `nf` and the swap intent.

## 10. Hash choice

| | Poseidon | Poseidon2 | SHA-256 / Keccak |
|---|---|---|---|
| Maturity | Moderate, active cryptanalysis | Lower | High |
| Constraints per hash | 216-264 [E] | Similar in R1CS | Roughly 27,000 / 150,000 (general knowledge) |
| SPEND at depth 20 | about 7,300 [E] | Similar | Around 1 million with SHA-256 [E] |
| Fits Soroban with this proof type | Plausible | Plausible | No |
| Collision, classical / quantum | 127 / about 85 bits, generic | Same | 128 / about 85 bits |
| Preimage, quantum | about 127 bits | Same | 128 bits |

Poseidon is the **weakest assumption in this design**. The [Poseidon Initiative](https://www.poseidon-initiative.info/) records attacks on reduced-round versions, not a break of full recommended parameters. Reports in 2026 say Ethereum's L1 plan [is moving away from it](https://postquantum.com/security-pqc/ethereum-roadmap-drops-poseidon/) (secondary source). A collision attack would allow minting. Original Poseidon is chosen over Poseidon2 for its longer review.

SHA-256 circuits suit binary-field or zkVM provers, which are not ready for direct verification on Soroban.

## 11. Encrypted notes

**Envelope**
```
plaintext = version(1) | asset(4) | value(8) | rcm(32) | memo(32)       77 bytes
info      = "spq/note/v1" | network_id | pool_address
aad       = cm
envelope  = X-Wing ciphertext(1120) | AEAD output(93)                  1,213 bytes
```

- Only transfers carry envelopes: exactly two, always the same size. Change and payment look alike. Together 2,426 bytes, within the 16,384-byte event limit.
- In the change note, `memo` holds the first 24 bytes of the recipient `id` plus the sent amount, so the sender can rebuild history.
- Withdraw, swap and deposit notes need no envelope. The wallet derives `rcm = HKDF(rk, op || nf || index)` and knows or reads the amounts.

**Receiving.** Decapsulate, open the AEAD, parse strictly, recompute `cm` with one's own `pk`, compare with the on-chain leaf. Any mismatch is ignored silently.

The contract **cannot check** that an envelope is honest. A payment counts only when the recipient's wallet finds it. A sender can prove payment later by showing `(pk, rcm, asset, value)`.

**Key privacy.** An observer must not learn whose key an envelope uses. [Maram and Xagawa](https://link.springer.com/chapter/10.1007/978-3-031-31368-4_1) prove this for round-3 Kyber. I found no published proof for the final FIPS 203 version or for X-Wing **[A3]**. One address used with many payers is recognizable to them if they compare notes.

**Scan cost.** One X-Wing decapsulation per envelope. ML-KEM has implicit rejection, so only the AEAD tag shows a match. A view tag would come after decapsulation and save almost nothing, so there is none. Bandwidth dominates: 1 million envelopes is 1.2 GB. Server-side detection would leak ownership, so clients download everything.

## 12. Storage and recovery

RPC events last [about 7 days](https://developers.stellar.org/docs/data/apis/rpc/api-reference/methods/getEvents), so events are never the only copy.

| Data | Where | Why |
|---|---|---|
| Nullifiers | Persistent, one entry each | Never temporary: expiry would allow a double spend. [Archived persistent entries cannot be recreated](https://developers.stellar.org/docs/learn/fundamentals/contract-development/storage/state-archival), only restored |
| Leaves | Persistent chunks | Tree can be rebuilt from contract state |
| Public asset and amount for deposits and swaps | Same chunks | Recover notes without envelopes |
| Envelopes | Call arguments and events | Indexed by an archiver |
| Proof parts, receipts | Temporary | Disposable |

**Event fields:** `version, op, ledger, epoch, first_position, cms[], nf, asset_in, v_pub, fee, asset_out, got, inner, envelopes[]`, with unused fields empty.

**Recovery from seed:** rebuild the tree from chunks and check its root; find deposits by deriving `inner` with a gap limit of 50; decrypt envelopes; compute `nf` for each note and follow spends to change and swap outputs; repeat until nothing new appears.

**Archiver:** untrusted for correctness because leaves are checked against the root. It can withhold envelopes. Anyone can run one. If all are lost, arguments remain in ledger history, which is slower to search **[A4]**.

Someone must keep paying rent on tree, asset and contract entries. Each operation extends what it touches.

## 13. Fees and relayer

1. The client asks for a quote: relayer address, fee, expiry.
2. The client proves with those values fixed in `ctx`.
3. The relayer simulates, uploads parts, submits, and pays network fees.
4. The contract pays `fee` from `v_pub`. The relayer cannot change any field.

Users can self-submit, but their Stellar account becomes linked to the action. The relayer sees the client's IP address unless Tor or similar is used. Transfers have no in-pool fee; the demo relayer sponsors them with a rate limit.

## 14. Compliance

- **At deposit:** optional screening contract with allow and block lists. In strict mode a deposit waits outside the tree until approved, or is refundable to its sender only. The allow-list needs no extra constraints.
- **At withdraw:** optional block-list check on the public recipient.
- **After deposit:** a bad deposit found later cannot be singled out. Proving membership in an approved set costs roughly 3,900 more constraints [E] and does not fit the 2^13 layout. Future work.
- **Selective disclosure:** reveal one note's opening `(pk, rcm, asset, value, pos)`. This proves its contents, not that it is unspent. A full viewing key reveals everything, permanently.
- **Issuer powers:** list only assets whose issuer flags have been checked. `held[asset]` keeps one asset's loss from spreading. If the real balance is below `held`, close deposits and swaps for it.
- **Admin:** may list assets, pause deposits and pause swaps. May **not** pause withdrawals, move funds or replace the verifier. A new version is a new pool.

## 15. Assumptions to verify

| # | Assumption | How to settle |
|---|---|---|
| A1 | SPEND costs about the same as Gloam's 2^13 circuits, leaving room for three insertions and a DEX call | `altproof` and `swap` measurements |
| A2 | Quantum security of the proof is about half its classical bits; exact bound not derived | Expert review |
| A3 | X-Wing and final ML-KEM-768 ciphertexts hide the recipient | Literature or expert review |
| A4 | Old call arguments can be recovered from public ledger archives in practice | Try it on testnet data |
| A5 | Circom's Poseidon with a set capacity value equals the host permutation with the same constants | Shared vectors |
| A6 | Soroban blocks re-entry into the pool during the DEX call | Adversarial contract on testnet |
| A7 | The chosen X-Wing library is correct and runs in the browser | Official vectors |
| A8 | Issuer flags for the testnet and mainnet USDC in use | Read the issuer account |
