# Tacita frozen interface

`crates/spec` and `vectors/spec.json` are the source of truth for formulas and bytes. This file overrides `spike-notes/PROTOCOL.md`, which used another field, hash, tree and proof system; its reasoning still applies. Only the coordinator edits this file or `crates/spec`.

## Relation (STARK, KoalaBear, Poseidon2 width 16)

Two inputs, two outputs, depth 32. Public values: the existing 65-element layout in `crates/statement/src/layout.rs`.

- `authority = H(TAG_AUTHORITY, spend_key)`; `owner = H(H(TAG_OWNER, authority), nullifier_key)`
- `inner = H(H(TAG_COMMITMENT, owner), blinding)`; `commitment = H(inner, value_block(value, asset))`
- `nullifier = H(H(TAG_NULLIFIER, nullifier_key), commitment)`
- Real inputs are in the tree at `root`. Dummy inputs have value 0 and skip membership.
- All four values are 64-bit. Inputs + public deposit = outputs + public withdrawal.
- One hidden asset for all four notes. It equals the public asset whenever a public amount is nonzero.
- 256-bit `binding` is absorbed by the transcript.

The spike circuit has a different note order and one key. It must be changed to this relation.

## Contract rules

- Deposits need no proof, so the pool always sets the public deposit to 0. Public asset is 0 exactly when withdrawal is 0. Asset 0 is reserved.
- The pool builds every public value itself from typed arguments and its own state, and rebuilds `binding = keccak256(Context::encode())`. It never accepts a binding from the caller. Binding limbs are 16 big-endian u16 values, in order.
- Digests on the wire are `spec::note::encode_digest` (32 bytes, little-endian u32, canonical only).
- Addresses in the binding are 56-byte strkey text, G or C only. `network` is the ledger network ID.
- The two nullifiers of a spend differ from each other and from every stored one. Nullifiers are persistent entries.
- **A deposit or spend output whose commitment is already recorded is rejected.** Identical notes share one nullifier, so only one could be spent. These commitments are persistent entries holding the leaf index.
- **Swap outputs have no uniqueness entry and no uniqueness check.** Their commitment depends on `got`, which is unknown when the footprint is fixed, so a keyed entry would fail any swap whose price moved. Anyone can create an identical leaf, because `inner_out` is public once the swap is submitted. This is safe because every leaf is backed by tokens measured when it is inserted, and identical leaves share one nullifier, so only the owner can spend them, and only once. A copy can only give the owner money; its tokens stay in the pool. Wallets count one note per commitment, never several.
- No storage key may depend on `got`, the ledger number or another value that can change between simulation and execution. The one exception is the leaf chunk when an insertion crosses a boundary; relayers simulate again and resubmit the same proof.
- Leaf chunks hold 64 leaves in a fixed 2,048-byte entry; the `leaves` view trims unused space.
- The relayer authorizes one argument, `keccak256(public_values)`, which covers the call through `binding`. Authorizing the full arguments repeats the proof and exceeds the transaction size limit.
- Tree: depth 32, empty leaf all zero, append-only. At most one stored root per ledger, last 256 kept.
- Relayer must authorize. Current ledger must not exceed `expiry_ledger`. Fee must be below withdrawal.
- Transfers: withdrawal, fee and asset are 0.
- Nullifiers are stored before any token or adapter call. Any failure reverts everything.
- Swap: `sold = withdrawal - fee`; the sold balance falls by exactly `withdrawal` in total; `got`, the measured rise in the bought asset, is at least `minimum_out`, above 0 and below 2^64; the pool completes and inserts `commitment(inner_out, got, asset_out)`.
- `held[asset]` tracks deposits and limits withdrawals.
- Asset numbers are listed in order and stay below the field order, so two listed numbers never reduce to the same field element.
- The pool is built with inline threshold 25, every other contract with 12. `scripts/build-contracts` is the only build path.
- Admin may list assets and adapters and pause deposits and swaps. Admin may not pause withdrawals or transfers, move funds, or replace the verifier. No upgrade function.

## Pool interface

```rust
initialize through __constructor(admin, verifier)
deposit(from: Address, asset: u32, amount: u64, inner: BytesN<32>) -> u32
transfer(spend: Spend, envelopes: (Bytes, Bytes)) -> u32
withdraw(spend: Spend, recipient: Address) -> u32
swap(spend: Spend, order: Order) -> u64

struct Spend { proof: Bytes, root: BytesN<32>, nullifiers: (BytesN<32>, BytesN<32>), commitments: (BytesN<32>, BytesN<32>),
               withdrawal: u64, asset: u32, expiry_ledger: u32, relayer: Address, fee: u64 }
struct Order { adapter: Address, asset_out: u32, minimum_out: u64, inner_out: BytesN<32>, route: Bytes }

views: root, is_known_root(root), next_index, is_spent(nullifier), leaves(chunk), asset(id), asset_count, held(id), verifier
verifier.verify(public_values: Bytes, proof: Bytes)
adapter.swap(token_in: Address, token_out: Address, amount_in: u64, minimum_out: u64, route: Bytes, pool: Address)
```

Binding bodies (`crates/spec/src/binding.rs`), each hashed with keccak256: transfer is the two envelope hashes, withdraw is the recipient, swap is `swap_body` with `route_hash = keccak256(route)`. Envelope hashes are keccak256.

Events carry everything a wallet or indexer needs: operation, first leaf index, all inserted commitments, nullifiers, envelopes for transfers; `inner`, asset and amount for deposits; `inner_out`, both assets, withdrawal, fee and `got` for swaps.

## Prover randomness

Every proof derives its salt and mask seeds inside the prover, with HKDF-SHA256 over fresh OS randomness, the witness and the public values, under separate labels. No wallet-facing API accepts a seed or generator. Failure of OS randomness is an error. Reused or predictable seeds reveal the spend key.

## Notes and keys

- Seed: 32 random bytes, never derived from a wallet signature. HKDF-SHA256, salt `network_id || pool strkey`, labels `spend`, `nullifier`, `blinding` and `encryption`. Field keys are 64 bytes through `reduce_digest`.
- Stellar accounts: HKDF-SHA256 over the seed, salt `network_id`. Label `account` gives a root; disposable account `i` is that root expanded with `i` as u32 BE. Label `public account` gives the key of the one built-in public account, which has no index and is not under the root. Each result is 32 bytes, used as an Ed25519 seed. The seed alone restores all of them, also after a move to a new pool.
- Envelope: HPKE base mode, X-Wing (ML-KEM-768 + X25519), HKDF-SHA256, ChaCha20-Poly1305. `info = "tacita/note/v1" || network_id || pool strkey`, `aad = commitment`. Plaintext, 81 bytes: version u8, asset u32 BE, value u64 BE, blinding 32, memo 36. Ciphertext 1120 + 97 = 1217 bytes. The pool rejects any other length.
- Address, version 2: `version (1) || pool tag (8) || owner (32) || X-Wing public key (1216) || checksum (8)`, as unpadded base64url. The pool tag is the first 8 bytes of `SHA-256(network_id || pool strkey)`. The ID is SHA-256 of `"tacita/address/v2"`, the tag, the owner and the key; the checksum is its first 8 bytes. A wallet refuses an address with another tag or version. `vectors/address.json` holds an example.
- Deposit, change and swap outputs go to oneself with blindings derived from the seed (`label || first nullifier || output index`, or `deposit || counter`), so they need no envelope.
- Recipients recompute the commitment and ignore any mismatch silently.
- A deposit counter is picked at random among the 256 after the last one seen, and recovery scans the same window. Two devices with one seed rarely pick the same counter, but they cannot see each other's reservations, so use one device per seed.
- Holding `authority`, `nullifier_key`, the blinding key and the decryption key views everything and cannot spend.
- Output order in transfers is random.

## Payments and what a wallet trusts

- The notes of a call stay reserved from before it is sent until the pool's events show it or its `expiry_ledger` has passed. No answer from a relayer releases them. `expiry_ledger` is at most 144 ledgers, about 12 minutes, ahead.
- While a call is open, another attempt at the same payment must spend the first real note of the first attempt, so at most one of them can land. A wallet makes another attempt by itself only in that way, or after every attempt has expired; once one attempt has landed or its note was spent elsewhere, it stops. A separate payment uses only unreserved notes and must be asked for.
- A wallet restored from a seed or from a copied file does not know its open calls. It waits 144 ledgers before it spends, unless the user asks for a separate payment.
- A payment is confirmed when the wallet itself finds the nullifiers and commitments of the call in the pool's events. A transaction hash is not a confirmation.
- The root covers commitments only. Nullifiers, envelopes, recipients and transaction hashes are taken from the event source. The wallet prefers RPC, uses an indexer for older events, and can rescan everything from another source.
- RPC is trusted for the root, the ledger number and recent events.

## Honest claims

Swaps hide who traded, not the assets, amounts or time. Unaudited testnet prototype. Soundness is stated with its basis: the Plonky3 calculator figure uses the bound of ePrint 2026/2056 in the random oracle model, and the figure under the older BCIKS20 bound is lower and is always given beside it. For the spike parameters these are 111 and about 91 bits; `docs/circuit.md` holds the current ones. The heuristic quantum figure is about 57 bits on the 113-bit basis and about 50 on the 101-bit basis. Never say quantum-safe or 128-bit post-quantum. Stellar account signatures and consensus are not post-quantum. Gloam built the earlier post-quantum pool on Stellar and is credited.
