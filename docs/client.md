# Wallet and command line

`crates/client` is the wallet, `crates/client-wasm` its browser package and `crates/cli` the `pqswap` command. The rules for payments and trust are in `SPEC.md`.

## Payments

- A payment ends as confirmed, expired or open. The command exits with 0 only when it is confirmed.
- For an open payment the command prints an ID. `--retry ID` tries the same payment again; at most one attempt can land. `--separate` makes another payment with other notes.
- `balance` lists open payments and the ledger after which they can no longer land.
- After `recover`, or when the wallet file was copied back, spending waits 144 ledgers, about 12 minutes.

- The command tries a payment up to three times by itself. Later attempts spend a note of the first one until all of them have expired. If an earlier attempt landed meanwhile, the command reports that one as the payment.
- When another call spent the notes of a payment, the command fails and says so. Look at `history` before you pay again.

## Chain data

- `sync` reads events from RPC. `--indexer` supplies only the events that RPC no longer has.
- `rescan` downloads everything again and replaces the local copy only when that worked. Use it when a payment seems to be missing.

## Wallet files

- The directory must be closed to other users. Files are written with mode 0600.
- `export-seed --reveal` prints the seed. Anyone who has it can spend everything.
- Services must use HTTPS, except on `127.0.0.1` and `localhost`.
- A deposit is signed only if it authorizes exactly one transfer of the stated amount to the pool.

## Known limits

- One device per seed. Two devices cannot see each other's reservations.
- Restoring a whole disk image keeps the file's identity, so the wallet does not notice that it is an older copy.
- The relayer and the RPC server see your network address. A relayer can single out a user with an unusual fee; the fee is public and limited by `--max-fee`.
- The default deployment file is relative to the current directory. Run the command from a checkout you trust.
- The lifetime of the deployed contracts is extended from outside with `scripts/extend-lifetime`. Without that they are archived after a few months and must be restored before use.

## Checks

`scripts/check-client` runs the wallet against a simulated pool, the browser package with and without SIMD, and the command line against local RPC, relayer and indexer stand-ins.
