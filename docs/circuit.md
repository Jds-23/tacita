# Spend circuit

This is the circuit `SPEC.md` describes, as built in `crates/statement`, `crates/proof-system`, `crates/prover`, `crates/browser` and `contracts/verifier`. Unaudited testnet prototype.

## Statement

The proof says that someone knows two input notes and two output notes such that:

- `authority = H(TAG_AUTHORITY, spend_key)`, `owner = H(H(TAG_OWNER, authority), nullifier_key)`;
- `inner = H(H(TAG_COMMITMENT, owner), blinding)`, `commitment = H(inner, value_block(value, asset))`;
- each input's `nullifier = H(H(TAG_NULLIFIER, nullifier_key), commitment)` is the public nullifier;
- each real input's commitment is a leaf of the depth-32 tree at the public `root`; a dummy input has value 0 and skips this check;
- each output's commitment is the public commitment;
- every value is below 2^64, and `in0 + in1 + deposit = out0 + out1 + withdrawal` as integers;
- all four notes share one hidden asset, and it equals the public asset whenever deposit or withdrawal is nonzero.

`H` is Poseidon2 over KoalaBear, width 16, in compression mode: `H(l, r) = P(l || r)[0..8] + l`. The binding (16 limbs of 16 bits) has no constraint. It enters the Fiat-Shamir transcript with the other public values, so a proof made for one binding fails for another.

What the circuit leaves to the pool:

- The pool must reject equal nullifiers. One note used as both inputs gives two equal nullifiers and counts its value twice.
- The pool must reject duplicate output commitments. Two equal outputs would share one nullifier, so only one could be spent.
- The pool must build every public value itself.
- Asset ids must be listed and below the field modulus. The pool reduces `asset` with `KoalaBear::from_u32`.
- The public asset must be 0 when deposit and withdrawal are 0. The circuit does not constrain it in that case.

What the verifier checks before the proof:

- All 65 public values are canonical field elements (error 5, `NonCanonicalElement`).
- **Every deposit, withdrawal and binding limb is below 2^16** (error 9, `LimbOutOfRange`). The circuit reads the limbs as field elements and does not range-check them. Without this check a limb such as `p - 1` would mean "minus one" and mint value (see `review/REPORT-final-circuit.md`, F1).

The limb rule is in `verify_spend` (`crates/proof-system/src/spend.rs`), with the ranges named in `crates/statement/src/layout.rs`. The contract, the native `prover::verify` and `prover::verify_encoded`, and the browser's `verify` all go through it. The lower-level `proof_system::verifier::verify` copies Plonky3's verifier and does not check limbs, so callers must not use it alone. **The verifier deployed on testnet (`267b940d…`) predates this check.** Its pool encodes the limbs from `u64` and `u16`, so it is not exposed.

## Trace

128 rows and 187 columns:

| Columns | Use |
|---|---|
| 0–15 | Poseidon2 input: left digest, right digest |
| 16–163 | every round output (128 full-round cells, 20 partial-round cells) |
| 164–171 | register: the owner and the nullifier-key state, held across rows. Carry bits on row 127 |
| 172 | Merkle direction bit (the ninth carry bit on row 127) |
| 173 | dummy flag |
| 174 | hidden asset, equal on all rows |
| 175–178, 179–182 | value bits and 16-bit limbs, built by shift and add |
| 183–186 | running balance per limb |

Every row computes one compression. Nineteen fixed periodic columns select which rows link to which.

| Rows | Content |
|---|---|
| 9–48 and 49–88 | inputs: authority, owner, nullifier key, inner, commitment (value row 15 and 55), nullifier, then 32 tree levels, root on row 48 and 88 |
| 89–91 and 105–107 | outputs: inner, commitment (value row 91 and 107) |
| 0–15, 40–55, 56–71 (held to 91), 92–107 | 16-bit range checks of the four value limbs |
| 127 | three 3-bit carries, offset 4, which close the four limb equations |

No selector is set on row 127, so the wraparound to row 0 constrains nothing. The constraint count is 329 and the maximum degree is 3. The quotient is committed as 8 chunks.

## Proof system

Plonky3 at `0d803737`, `p3-uni-stark` with `HidingFriPcs`:

- Field KoalaBear (`p = 2^31 - 2^24 + 1`), challenges in its degree-5 extension (about 2^154.9).
- Keccak-256 Merkle trees with 4-element salts, and a Keccak-256 transcript under the domain `pqswap/spend/v1/koalabear5/keccak256`.
- Blowup 2^8, 24 queries, arity 8 (two folds from 2^16 to 2^10), final polynomial of 4 coefficients.
- Grinding of 10 bits before the batching challenge, 4 bits before each fold and 18 bits before the queries.
- Zero knowledge: each column gets 128 random rows and 5 random codewords. Each proof opens each column at 34 points (2 out-of-domain points of 5 base coordinates, and 24 queries). The hiding budget is `2 * (24 + 5 * 2) = 68 <= 128`.
- The prover derives its salt and mask seeds with HKDF-SHA256 over 32 fresh bytes of OS randomness, the witness and the public values, under the labels `pqswap/prover/v1/salt` and `pqswap/prover/v1/mask`. If OS randomness fails, it returns an error. No API accepts a seed.

The on-chain verifier (`contracts/verifier`) decodes a fixed-shape proof and runs the same checks as Plonky3's `verify_with_preprocessed`, with the shape fixed in code.

## Soundness

All figures are for the final parameters above, 474 batched columns and 329 constraints. Two independent computations give the same numbers: Plonky3's calculator (`review/final -- security`) and a separate script (`review/soundness-final.py`).

| Basis | Bits | Binding terms |
|---|---|---|
| Proven, round-by-round in the random-oracle model (ePrint 2024/1553), Johnson-regime line bound of ePrint 2026/2056 Thm 5.12; Plonky3's calculator | **113** (113.57 with 154 field bits, 113.66 with 154.94) | query phase, batching and folding, all about 113.6 |
| Proven, same structure under the older BCIKS20 bound (ePrint 2020/654), m ≥ 3 | **101** (100.99 with 154.94 field bits, 100.05 with 154) | batching (473 · ε_ca) and the first fold |
| Unique decoding only | 41.9 | query phase |
| Conjectured (random-words bound) | 128 | Keccak-256 collision cap |

The 113-bit figure depends on a 2026 bound. The 101-bit figure uses the older bound and is always stated beside it.

The heuristic quantum figure halves the round-by-round error exponent, as in the QROM analysis of Chiesa, Manohar and Spooner (2019), with Grover-halved grinding. It is about 57 bits on the 113-bit basis and about 50 bits on the 101-bit basis. Keccak-256 collisions cost about 2^85 quantum queries (BHT). These are heuristic estimates, not proofs. Stellar account signatures and consensus are not post-quantum.

## Measured

- Verifier WASM 124,625 bytes, of a limit of 131,072. One verification takes 211.7M to 216.9M CPU instructions in the local host, depending on proof length. The limb check adds 429 bytes and 7,237 instructions, measured on the same proofs.
- Proofs are 80.1 to 83.0 KB. Length depends only on how the public query indices share Merkle paths.
- Native proving takes 0.15 to 0.18 s.

Checks: `scripts/check-circuit` (bench suite: 75 forged traces, 2 mints through out-of-range limbs, 24 limb positions at 65535, 65536 and `p - 1`, 23 structural mutations, 1,024 bit flips, seed-leak attacks) and `review/final`.
