# Contracts

Interface and rules: [SPEC.md](../SPEC.md). This file adds what the contracts fix beyond it, and what was measured.

## Client notes

- **Admin functions:** `list_asset(token) -> u32`, `set_adapter(adapter, is_allowed)`, `set_deposits_paused(is_paused)`, `set_swaps_paused(is_paused)`. IDs start at 1 and a token is listed once.
- **Leaves:** `leaves(chunk)` returns up to 256 leaves of 32 bytes joined together, only the filled ones, and empty bytes past the end.
- **Route bytes (Soroswap adapter):** 2 to 4 raw 32-byte contract IDs joined together, from the sold token to the bought token, both included.
- **Events** carry their name as first topic (`deposit`, `transfer`, `withdraw`, `swap`), then the asset IDs. Data is a map; field names are in `contracts/pool/src/event.rs`.
- **Errors:** `contracts/pool/src/error.rs`. A failed verifier, adapter or token call becomes `ProofRejected`, `AdapterFailed` or `TokenFailed`; the inner cause is in the simulation diagnostics.
- A root is replaced by a later insertion in the same ledger. Prove against a root from a closed ledger.

## Footprint changes between simulation and execution

A transaction can only touch the ledger entries found by its simulation. Two keys depend on state that others can change:

| Entry | Changes when | Effect |
|---|---|---|
| `Commitment(bought note)` in a swap | The price moves, so `got` differs | The transaction fails and the notes stay unspent |
| `Leaves(chunk)` | Another insertion crosses a multiple of 256 leaves | Same |

The proof does not depend on either, so the relayer simulates again and resubmits the same proof. For the second case it can also add the next chunk to the footprint in advance.
