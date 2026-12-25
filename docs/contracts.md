# Contracts

Interface and rules: [SPEC.md](../SPEC.md). This file adds what the contracts fix beyond it, and what was measured.

## Client notes

- **Admin functions:** `list_asset(token) -> u32`, `set_adapter(adapter, is_allowed)`, `set_deposits_paused(is_paused)`, `set_swaps_paused(is_paused)`. IDs start at 1 and a token is listed once.
- **Leaves:** `leaves(chunk)` returns up to 64 leaves of 32 bytes joined together, only the filled ones, and empty bytes past the end.
- **Route bytes (Soroswap adapter):** 2 to 4 raw 32-byte contract IDs joined together, from the sold token to the bought token, both included.
- **Events** carry their name as first topic (`deposit`, `transfer`, `withdraw`, `swap`), then the asset IDs. Data is a map; field names are in `contracts/pool/src/event.rs`.
- **Errors:** `contracts/pool/src/error.rs`. A failed verifier, adapter or token call becomes `ProofRejected`, `AdapterFailed` or `TokenFailed`; the inner cause is in the simulation diagnostics.
- **Relayer authorization:** the relayer approves one argument, `keccak256(public values)`, not the call arguments. Soroban repeats authorized arguments in the transaction, so approving the full call carried the proof twice: 175,000 bytes against a limit of 132,096. Simulation returns the right entry.
- A root is replaced by a later insertion in the same ledger. Prove against a root from a closed ledger.

## Simulation and execution

A transaction can only touch the ledger entries found by its simulation, so storage keys must not depend on values that change in between. Audit of every key:

| Key | Depends on | Can change |
|---|---|---|
| Instance, `Tree` (frontier and 256 roots) | nothing | no |
| `Nullifier`, `Commitment`, `Adapter`, `Asset`, `Held` | call arguments | no |
| `Leaves(chunk)` | next leaf index | **yes**, when an insertion crosses a multiple of 64 leaves |
| `Asset`, `AssetOf`, `Held` in `list_asset` | asset count | only between two admin calls |

A swap output has no key. Entry sizes are fixed, so the declared write bytes stay right too.

After a chunk boundary the transaction fails, the notes stay unspent, and the same proof works after a new simulation. A renewal of an old entry's lifetime between the two steps can also raise the fee above the declared one, with the same remedy.
