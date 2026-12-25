# Relayer and indexer

Two optional, untrusted services for testnet. `docs/api.md` describes their HTTP interface. Neither receives keys or witness data.

## Run

```
scripts/services
```

The first run creates `.services/relayer.secret` (mode 0600) and prints the address to fund. The next run starts the indexer on `127.0.0.1:8701` and the relayer on `127.0.0.1:8702`. Ctrl-C stops both; the relayer first finishes the transactions it has sent, which can take up to 90 seconds.

At startup the relayer sends one transaction from its own account when channel accounts or trustlines are missing. With the shipped policy the first start moves 80 XLM into four channel accounts.

| Variable | Default |
|---|---|
| `PQSWAP_DEPLOYMENT` | `deployments/testnet.json` |
| `PQSWAP_RPC_URL` | `rpc_url` of the deployment |
| `PQSWAP_INDEXER_LISTEN` | `127.0.0.1:8701` |
| `PQSWAP_INDEXER_DATABASE` | `.services/indexer.sqlite`; the script adds the pool address to the name |
| `PQSWAP_INDEXER_POLL_MS` | `2500` |
| `PQSWAP_RELAYER_LISTEN` | `127.0.0.1:8702` |
| `PQSWAP_RELAYER_POLICY` | `scripts/relayer-policy.json` |
| `PQSWAP_RELAYER_SECRET_FILE` | `.services/relayer.secret` |
| `PQSWAP_RELAYER_SECRET` | unset; replaces the file |
| `PQSWAP_RELAYER_JOURNAL` | `.services/submissions.sqlite` |
| `PQSWAP_RELAYER_SPONSOR_FILE` | `.services/sponsor.json` |

Neither service speaks TLS. Behind a proxy, limit clients in the proxy: the relayer sees only the proxy's address.

## Relayer

- Checks the call against its policy, simulates it and signs one argument, `keccak256(public_values)`. It refuses a simulation that asks for any other authorization.
- Each transaction is paid by a channel account derived from the relayer key, so calls run in parallel without sharing a sequence number. The relayer account is the operation source.
- When few leaves are left in a chunk, it adds the next chunk to the footprint, and 0.44 XLM and 3 million instructions to the limits. The unused part is refunded. If a transaction still fails because its footprint or fee was outgrown, the relayer simulates again and sends the same proof, up to three transactions in total.
- It answers as soon as the network accepts the transaction, and follows it until it lands, fails or expires. The answer means submitted, not confirmed; see `docs/api.md`.
- Pending calls and the last 4,096 landed ones are kept in the journal, so repeated and conflicting calls are recognised after a restart. The journal holds nullifiers, commitments and transaction hashes, not proofs. If it is deleted while a call is pending, a conflicting call is no longer recognised; the pool still accepts only one of them.
- During an RPC outage pending calls keep their nullifiers and channel accounts until RPC answers again.

Policy, in stroops unless named otherwise:

- `fee_stroops` is the price of a withdrawal or swap, converted with `stroops_per_whole_asset`. Those rates are fixed numbers and do not follow the market.
- `maximum_cost_stroops` is the highest fee limit the relayer signs. `channel_minimum_stroops` must cover it.
- `sponsored_stroops_per_day` limits transfers, which pay no fee. It counts fee limits, not the lower amounts charged, and survives restarts.

A withdrawal or swap that fails on chain pays no fee, so the relayer loses the network cost. Only the submission rate limit bounds this.

## Indexer

- Reads pool events from RPC, rebuilds the tree and serves it only while its root equals the pool's root. During an RPC outage it keeps serving the last verified state.
- RPC keeps events for about seven days. After a longer gap the indexer restores the missing leaves from the pool's storage. The missing events, including their envelopes, are gone, and the log counts them as `without_events`.
- If the log says that the root differs, stop the indexer, delete its database and start it again within the seven days.

## Check

`scripts/check-services` builds the contracts and binaries and runs the real services against a local ledger that executes the real pool WASM with testnet's fee settings. Most cases use the stub verifier. The wallet case uses the real verifier and real proofs. It sends nothing to testnet. If it fails, it prints the directory with the logs.

## Logs

Logs hold operation names, results, fee limits, ledger numbers and the relayer's address. They hold no request bodies, transaction hashes, nullifiers, recipients or client addresses.
