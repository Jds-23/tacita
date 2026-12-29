# Relayer, faucet and indexer

Three optional, untrusted services for testnet. `docs/api.md` describes their HTTP interface. None of them receives keys or witness data.

## Run

```
scripts/services
```

The first run creates `.services/relayer.secret` (mode 0600) and prints the address to fund. The next run starts the indexer on `127.0.0.1:8701` and the relayer on `127.0.0.1:8702`. `scripts/demo` also starts the faucet on `127.0.0.1:8703`. Ctrl-C stops them; the relayer first finishes the transactions it has sent, which can take up to 90 seconds.

At startup the relayer sends one transaction from its own account when channel accounts or trustlines are missing. With the shipped policy the first start moves 80 XLM into four channel accounts.

| Variable | Default |
|---|---|
| `TACITA_DEPLOYMENT` | `deployments/testnet.json` |
| `TACITA_RPC_URL` | `rpc_urls` of the deployment; one or more URLs in order of preference, separated by spaces |
| `TACITA_INDEXER_LISTEN` | `127.0.0.1:8701` |
| `TACITA_INDEXER_DATABASE` | `.services/indexer.sqlite`; the script adds the pool address to the name |
| `TACITA_INDEXER_POLL_MS` | `2500` |
| `TACITA_RELAYER_LISTEN` | `127.0.0.1:8702` |
| `TACITA_RELAYER_POLICY` | `scripts/relayer-policy.json` |
| `TACITA_RELAYER_SECRET_FILE` | `.services/relayer.secret` |
| `TACITA_RELAYER_SECRET` | unset; replaces the file |
| `TACITA_RELAYER_JOURNAL` | `.services/submissions.sqlite` |
| `TACITA_RELAYER_SPONSOR_FILE` | `.services/sponsor.json` |
| `TACITA_FAUCET_LISTEN` | `127.0.0.1:8703` |
| `TACITA_FAUCET_POLICY` | `scripts/faucet-policy.json` |
| `TACITA_FAUCET_SECRET_FILE` | `.services/faucet.secret` |
| `TACITA_FAUCET_JOURNAL` | `.services/deposits-<pool address>.sqlite` |
| `TACITA_CLIENT_ADDRESS` | `peer`; or `x-real-ip` behind a trusted proxy |
| `TACITA_FRIENDBOT_URL` | `https://friendbot.stellar.org` |

No service speaks TLS. Behind a proxy the relayer and the faucet see only the proxy's address, so all visitors would share one client limit. Set `TACITA_CLIENT_ADDRESS=x-real-ip` to use the address in the `X-Real-IP` header instead. Do this only when the proxy overwrites that header and nothing else can reach the services, because anyone who can set it can avoid the limits. Without exactly one valid address in the header, the proxy's address counts. Addresses are kept only in memory, as a keyed hash of the IPv4 address or the IPv6 /64 network.

## RPC servers

All three services use the first server of the list that works and return to an earlier one once it answers again. The log names servers by position, because a URL can hold a key.

- A server is checked before use and every 10 seconds while in use: it must serve the right network and be at most 6 ledgers behind the highest ledger any server reported in the last 90 seconds. If its last ledger is more than 60 seconds old, or it does not say, the others are asked too.
- A server that fails, times out after 10 seconds or sends an answer that cannot be decoded is left for 15 seconds, then for up to 60. If none is left, all are checked again on every request. Requests that wait for the same check share its result.
- Reads that belong together, such as a simulation and the tree, come from one server.
- A backup server can be a few ledgers behind. Account balances and sequence numbers are used only from a ledger at least as new as the newest one seen, and a simulation from an older ledger is not believed when it refuses a call. The services wait up to 30 seconds for such a server.
- At startup at least one server must answer, otherwise the service exits.

The servers are run by others and see the service's IP address and its requests. They are public, rate limited and without guarantees.

## Relayer

- Checks the call against its policy, simulates it and signs one argument, `keccak256(public_values)`. It refuses a simulation that asks for any other authorization.
- Each transaction is paid by a channel account derived from the relayer key, so calls run in parallel without sharing a sequence number. The relayer account is the operation source.
- When few leaves are left in a chunk, it adds the next chunk to the footprint, and 0.44 XLM and 3 million instructions to the limits. The unused part is refunded. If a transaction still fails because its footprint or fee was outgrown, the relayer simulates again and sends the same proof, up to three transactions in total.
- It answers as soon as the network accepts the transaction, and follows it until it lands, fails or expires. The answer means submitted, not confirmed; see `docs/api.md`.
- Pending calls and the last 4,096 landed ones are kept in the journal, so repeated and conflicting calls are recognised after a restart. The journal holds nullifiers, commitments and transaction hashes, not proofs. If it is deleted while a call is pending, a conflicting call is no longer recognised; the pool still accepts only one of them.
- During an outage of all RPC servers pending calls keep their nullifiers and channel accounts until one answers again. New calls are refused as `unavailable`.
- When the answer to a sent transaction is lost, the same signed transaction goes to the next server, so it can land only once. A transaction counts as expired only when a server with the whole period in its history does not have it, and no other server that answers has it or is still before the deadline.

Policy, in stroops unless named otherwise:

- `fee_stroops` is the price of a withdrawal or swap, converted with `stroops_per_whole_asset`. Those rates are fixed numbers and do not follow the market.
- `maximum_cost_stroops` is the highest fee limit the relayer signs. `channel_minimum_stroops` must cover it.
- `sponsored_stroops_per_day` limits transfers, which pay no fee. It counts fee limits, not the lower amounts charged, and survives restarts.

A withdrawal or swap that fails on chain pays no fee, so the relayer loses the network cost. Only the submission rate limit bounds this.

## Faucet

- Pays 100 XLM per request from its own account as a normal pool deposit, so the wallet gets a private note and needs no Stellar account. The amount is fixed in the code. It refuses to start on any network except testnet.
- `target/release/faucet` creates its key (mode 0600) and funds the account through friendbot on the first start, and asks friendbot again when the balance falls below `low_balance_stroops`.
- Pays one deposit at a time, about one per ledger. `waiting` limits the queue.
- The same `inner` is never paid twice. The journal remembers it, and because the amount is fixed, the pool also refuses the repeated note if the journal is lost.
- A second transaction for an `inner` is built only after the first was refused, failed, or expired unseen. A restart follows unfinished deposits before it accepts requests for them.
- `deposits_per_day.total` counts pending and landed deposits per UTC day in the journal, which survives restarts. Attempts that end without a deposit are not counted there.
- `deposits_per_day.client` is kept in memory and counts every attempt that reached signing. It refills evenly over 24 hours, so one client can get up to twice the number in a day, and a restart resets it. On one computer every browser is the same client.

## Indexer

- Reads pool events from RPC, rebuilds the tree and serves it only while its root equals the pool's root. During an outage of all RPC servers it keeps serving the last verified state.
- RPC keeps events for about seven days. After a longer gap the indexer restores the missing leaves from the pool's storage. The missing events, including their envelopes, are gone, and the log counts them as `without_events`.
- Each update reads from one server and starts again on the next one if that server fails or its events do not match the pool's root. A server that is behind the indexer is not used to go back.
- If a server lacks older events, the indexer takes them from the server with the longest history. While a server that might have them does not answer, it waits up to 10 minutes before it restores leaves without events.
- If the log says that the root differs on every server, stop the indexer, delete its database and start it again within the seven days.

## Check

`scripts/check-services` builds the contracts and binaries and runs the real services against a local ledger that executes the real pool WASM with testnet's fee settings. Most cases use the stub verifier. The wallet case uses the real verifier and real proofs. The outage cases put three failing servers in front of that ledger. It sends nothing to testnet. If it fails, it prints the directory with the logs.

## Logs

Logs hold operation names, results, fee limits, ledger numbers and the relayer's or faucet's address. They hold no request bodies, transaction hashes, nullifiers, recipients or client addresses.
