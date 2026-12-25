# Plonky3 STARK verification on Soroban

Date: 2026-12-25. Verdict: **GO-WITH-CHANGES**.

A hiding (zero-knowledge) Plonky3 FRI proof of the full 2-in/2-out spend at Merkle depth 32 verifies in one Soroban testnet transaction.
The changes needed are: keep the verifier in its own contract, pin and audit the fixed-shape verifier driver, and accept roughly 80 KB proofs.

## Measured

| Metric | Value | Limit | Where |
| --- | --- | --- | --- |
| CPU instructions, whole transaction | 170,354,021 (177,167,532 declared) | 400,000,000 | testnet |
| Memory | 2,606,090 B | 41,943,040 B | testnet |
| Transaction envelope | 80,468 B | 132,096 B | testnet |
| Fee charged | 229,252 stroops (0.0229 XLM) | - | testnet |
| CPU instructions, contract call only | 168.6M to 170.3M | 400,000,000 | local host, real WASM |
| Proof size | 79,702 to 83,958 B, varies per proof | 131,072 B in contract | local |
| Public values | 260 B | - | local |
| Verifier WASM | 129,271 B | 131,072 B | build |
| Native prover | 145 to 204 ms | - | M3 Pro |
| WASM prover, no SIMD, no threads | 577 to 1,303 ms, 106 MB memory | - | Node, not a browser |
| WASM prover, SIMD | 451 to 584 ms, 106 MB memory | - | Node, not a browser |
| Two-column AIR, same parameters | 92,055,462 CPU, 50,222 B proof | - | local host, real WASM |
| Poseidon2 compression in contract | 218,760 CPU | - | local host, real WASM |

The machine was shared with other builds, so prover times are noisy.

Testnet verifier: `CCM7JKYGGG535M476ACUX5DWD7CHIDNZ6L4LDDJPKIL636J7PYJHKUU5`.
Accepted proof: transaction `113590d4df053fa8fe0e45a273603813ee84f5585db0f931e0c521979cc40bac`, ledger 6430393.
The tampered proof was rejected on testnet in simulation with contract error 8. It was not submitted as a failing transaction.

## Estimated, not measured

- Inserting two leaves in a depth-32 tree needs at most 64 compressions, about 14M CPU.
- A pool transaction (verification, insertion, nullifiers, token transfer) should land near 200M CPU. Adding the 71.4M SLH-DSA check measured in the sibling project gives about 270M. No pool contract was built, and passing the proof through a cross-contract call was not measured.
- Network-wide throughput is about 9 spends per 5 s ledger: 3 per cluster by CPU (580M / 177M) over 3 clusters, and 10 by ledger transaction bytes (864,000 / 80,468).

## Statement proven

- Two inputs and two outputs, tree depth 32, 128 rows by 187 columns, constraint degree 3, 65 public values.
- Owner key derivation, note commitments, nullifiers, Merkle membership, dummy inputs, 64-bit ranges, value balance with public deposit and withdrawal, one asset per transaction that stays hidden for private transfers.
- 256-bit external binding value, bound through the transcript.
- Spend authority is knowledge of a hash preimage inside the proof.

## Parameters

- Plonky3 git `0d803737b681774186cd283b1fd2d8e493655c82` (unreleased, after 0.8.0), soroban-sdk 30.0.0, protocol 30.
- KoalaBear, quintic extension, Poseidon2 width 16 in the circuit.
- Keccak-256 through the host for Merkle trees and Fiat-Shamir.
- `HidingFriPcs` and `MerkleTreeHidingMmcs`: 4 salt elements, 5 random codewords.
- Blowup 2^8, 24 queries, 18 query grinding bits, folding arity 8, final polynomial 2^2.
- Contract profile: `opt-level = "z"`, inline threshold 25 (`.cargo/config.toml`), LTO, overflow checks on.

## Security

| Measure | Bits |
| --- | --- |
| Proven soundness, classical (Plonky3 calculator, Johnson regime, random oracle model) | 111 |
| Conjectured soundness, classical, capped by Keccak collisions | 128 |
| Poseidon2 digest collisions, classical (248-bit digest) | about 124 |
| Grover against Fiat-Shamir, heuristic worst case | about 55 from the proven figure, 64 from the conjectured one |
| Quantum collisions (BHT, needs huge quantum memory) | about 85 Keccak, 83 Poseidon2 |

- Nothing here depends on elliptic curves or a trusted setup, so Shor's algorithm does not apply. It does not reach 100 quantum bits by the Grover heuristic.
- The strong capacity conjecture used by older STARK deployments has been refuted; the 111-bit figure does not use it.
- Bits come from Plonky3's calculator and were not independently derived.
- Zero-knowledge rests on Plonky3's hiding construction. The hiding row budget is checked (68 of 128), but there is no separate proof or audit of it here.

## Blowup against queries

All rows are the full spend in the local host with real WASM. Prover times are single runs.

| log blowup | queries | proven | conjectured | CPU | proof B | prover ms |
| --- | --- | --- | --- | --- | --- | --- |
| 4 | 22 | 61 | 104 | 147923238 | 63094 | 14 |
| 6 | 14 | 59 | 101 | 122042146 | 50038 | 45 |
| 8 | 11 | 61 | 105 | 112666289 | 45462 | 240 |
| 4 | 42 | 101 | 128 | 222930602 | 106614 | 26 |
| 5 | 34 | 102 | 128 | 198540030 | 94422 | 67 |
| 6 | 28 | 101 | 128 | 176938002 | 83094 | 45 |
| 7 | 24 | 101 | 128 | 165310128 | 77654 | 139 |
| 8 | 22 | 105 | 128 | 161630066 | 77334 | 161 |
| 8 | 24 | 111 | 128 | 168650272 | 81142 | 206 |
| 9 | 20 | 106 | 128 | 155137196 | 74070 | 306 |
| 6 | 32 | 112 | 128 | 194729364 | 94230 | 43 |
| 5 | 44 | 119 | 128 | 235383510 | 115702 | 37 |
| 4 | 54 | 119 | 128 | 263459514 | 129398 | 38 |
| 8 | 28 | 114 | 128 | 185994738 | 92310 | 167 |

Settling for about 100 conjectured bits cuts the cost to 113M to 148M CPU and 45 to 63 KB, but proven soundness falls to about 60 bits.

## Splitting over several transactions

Not needed: one transaction uses 43% of the CPU limit. It was not implemented.
A split would have to store the proof or an intermediate state (contract data entries are capped at 65,536 B, so an 80 KB proof needs two), pay write fees, and handle abandoned verifications.

## Network limits

Read from live network settings with `stellar network settings` on 2026-12-25; testnet and mainnet matched. Raw output is in `measurements/settings-*.json`.

- Transaction: 400M CPU, 41,943,040 B memory, 132,096 B size, 132,096 B writes, 400 footprint entries, 200 disk reads, 200 writes.
- Ledger: 580M CPU, 3 clusters, 864,000 B of transactions.
- Contract code 131,072 B, contract data entry 65,536 B.
- Useful host functions: sha256 and keccak256. Host Poseidon, Poseidon2 and field arithmetic cover only BN254 and BLS12-381 scalars. There is no 31-bit or Goldilocks field support, so all field work runs in WASM.

## What was checked

`scripts/check` enforces the mainnet limits in the local host and covers:

- 3 valid statements accepted, also by the upstream Plonky3 verifier.
- 96 single-bit proof changes, 65 public value changes and 7 malformed encodings rejected.
- 5 proofs from cheating witnesses rejected: inflated output, wrapped balance, note outside the tree, foreign asset, dummy with value.
- Changing any single trace cell breaks a constraint, except cells listed as intentionally free. This does not detect multi-cell soundness gaps.
- Poseidon2 matches Plonky3.

## Blockers and risks

1. Only 1,801 B of WASM headroom. Pool logic needs a second contract, and a larger circuit may not fit.
2. Upstream's verifier costs 1,495M CPU because it recomputes the constraint degree symbolically. The replacement driver in `crates/proof-system/src/verifier.rs` skips that for a fixed shape. It is custom, security-critical and unaudited.
3. The circuit, note format and pinned pre-release Plonky3 are unaudited.
4. Proofs use about 61% of the transaction size limit, leaving about 51 KB for signatures and encrypted notes.
5. Proving was not run in a real browser or on a phone.

## Reproduce

```
scripts/check
scripts/tradeoffs
scripts/testnet
```
