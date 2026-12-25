# Relayer, faucet and indexer HTTP API

The types are in `crates/api`; `scripts/check-client` parses every example below into them. No service ever receives keys, seeds, blindings, viewing keys, addresses of notes or witness data. All are optional and untrusted.

## Conventions

- JSON over HTTPS. Plain HTTP is accepted by the client only for `127.0.0.1` and `localhost`.
- Bytes are lowercase hex without a prefix. Digests are `spec::note::encode_digest`, 32 bytes.
- Every 64-bit amount is a canonical decimal string. Asset numbers, ledgers and leaf positions are JSON numbers.
- Stellar addresses are strkey text, G or C only.
- Success is status 200. Any other status carries an `ErrorBody`. Redirects are not followed.
- Browsers call the services, so send permissive CORS headers. Do not log client addresses with request bodies.

```json ErrorBody
{
  "error": "nullifier_spent"
}
```

Codes: `malformed_request`, `unsupported_asset`, `fee_too_low`, `expired`, `unknown_root`, `nullifier_spent`, `nullifier_pending`, `duplicate_commitment`, `simulation_failed`, `rate_limited`, `out_of_range`, `unavailable`.

`nullifier_pending` means that another call with the same nullifier may still land; wait and sync, and do not treat the notes as spent or as free. `duplicate_commitment` is retryable: the client syncs and builds the call again with another blinding.

## Relayer

### `POST /v1/quote`

The relayer address, fee and expiry are bound by the proof, so the client asks first. `asset` is the asset being withdrawn or sold. The amount is not sent.

```json QuoteRequest
{
  "operation": "swap",
  "asset": 1
}
```

```json QuoteRequest
{
  "operation": "withdraw",
  "asset": 1
}
```

```json QuoteRequest
{
  "operation": "transfer"
}
```

```json QuoteResponse
{
  "relayer": "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N",
  "fee": "10000",
  "expiry_ledger": 6431000
}
```

`fee` is in units of `asset`. It must be `"0"` for transfers. The client refuses a fee above the user's limit, an expiry that has passed, and one more than 144 ledgers ahead of the ledger it last read. The notes stay reserved until that ledger, so quote as little as is practical.

### `POST /v1/submit`

The body is the complete pool call with its proof. Every field except the proof is bound by it, so the relayer can only submit or refuse.

```json SubmitRequest
{
  "operation": "transfer",
  "spend": {
    "proof": "00ff",
    "root": "0101010101010101010101010101010101010101010101010101010101010101",
    "nullifiers": [
      "0202020202020202020202020202020202020202020202020202020202020202",
      "0303030303030303030303030303030303030303030303030303030303030303"
    ],
    "commitments": [
      "0404040404040404040404040404040404040404040404040404040404040404",
      "0505050505050505050505050505050505050505050505050505050505050505"
    ],
    "withdrawal": "0",
    "asset": 0,
    "expiry_ledger": 6431000,
    "relayer": "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N",
    "fee": "0"
  },
  "envelopes": [
    "aaaaaa",
    "bbbbbb"
  ]
}
```

```json SubmitRequest
{
  "operation": "withdraw",
  "spend": {
    "proof": "00ff",
    "root": "0101010101010101010101010101010101010101010101010101010101010101",
    "nullifiers": [
      "0202020202020202020202020202020202020202020202020202020202020202",
      "0303030303030303030303030303030303030303030303030303030303030303"
    ],
    "commitments": [
      "0404040404040404040404040404040404040404040404040404040404040404",
      "0505050505050505050505050505050505050505050505050505050505050505"
    ],
    "withdrawal": "5000000",
    "asset": 1,
    "expiry_ledger": 6431000,
    "relayer": "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N",
    "fee": "10000"
  },
  "recipient": "GADAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDANWXK"
}
```

```json SubmitRequest
{
  "operation": "swap",
  "spend": {
    "proof": "00ff",
    "root": "0101010101010101010101010101010101010101010101010101010101010101",
    "nullifiers": [
      "0202020202020202020202020202020202020202020202020202020202020202",
      "0303030303030303030303030303030303030303030303030303030303030303"
    ],
    "commitments": [
      "0404040404040404040404040404040404040404040404040404040404040404",
      "0505050505050505050505050505050505050505050505050505050505050505"
    ],
    "withdrawal": "5000000",
    "asset": 1,
    "expiry_ledger": 6431000,
    "relayer": "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N",
    "fee": "10000"
  },
  "order": {
    "adapter": "CACAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAINCW",
    "asset_out": 2,
    "minimum_out": "4900000",
    "inner_out": "0606060606060606060606060606060606060606060606060606060606060606",
    "route": "07070707070707070707070707070707070707070707070707070707070707070808080808080808080808080808080808080808080808080808080808080808"
  }
}
```

Real envelopes are 1217 bytes and real proofs are far longer than in these examples.

```json SubmitResponse
{
  "transaction": "0909090909090909090909090909090909090909090909090909090909090909"
}
```

`transaction` means submitted, not confirmed: the network accepted that transaction, but it can still fail or expire. When the pool grows during submission, the relayer sends the same proof again in another transaction, so the hash can change. A client confirms a call from the pool's events, by its nullifiers and commitments, not from this hash. `unavailable` is not final either: the call may still land.

Sending the same call again is safe at any time. While it is pending or after it has landed, the answer is the latest transaction; after it has failed or expired, the call is tried again. A different call with one of the same nullifiers gets `nullifier_pending` while the first may still land, `nullifier_spent` once the first has landed, and is accepted once the first has failed or expired. Neither error names the first call or its transaction.

Before paying, check that `relayer` is your account, `fee` covers your quote, `expiry_ledger` has not passed, and simulation succeeds.

## Faucet

Testnet only. It pays a fixed deposit of one asset from its own account, so a wallet without a Stellar account gets a private note.

### `GET /v1/faucet`

```json FaucetStatus
{
  "network": "cee0302d59844d32bdca915c8203dd44b33fbb7edc19051ea37abedf28ecd472",
  "pool": "CAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQC526",
  "account": "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N",
  "asset": 1,
  "amount": "1000000000",
  "remaining": 90
}
```

`account` pays and is public. `remaining` is how many deposits it can still pay today.

### `POST /v1/faucet`

`inner` comes from the wallet's prepared deposit of exactly `asset` and `amount`.

```json FaucetRequest
{
  "asset": 1,
  "inner": "0606060606060606060606060606060606060606060606060606060606060606"
}
```

```json FaucetResponse
{
  "transaction": "0909090909090909090909090909090909090909090909090909090909090909"
}
```

`transaction` means submitted, not confirmed; confirm the deposit from pool events by its `inner`. The same `inner` is paid once: a repeated request gets the latest transaction, or tries again after a failure. `duplicate_commitment` means that the note is already in the pool. `unavailable` is not final: the deposit may still land, and asking again with the same `inner` is safe. `rate_limited` also covers the daily limits and a full queue.

## Indexer

The client rebuilds the tree from events and compares its root with the pool's root from RPC. It rejects gaps, reordering, changed amounts and changed commitments. It cannot detect a changed envelope, transaction hash or ledger number.

### `GET /v1/status`

```json StatusResponse
{
  "network": "cee0302d59844d32bdca915c8203dd44b33fbb7edc19051ea37abedf28ecd472",
  "pool": "CAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQC526",
  "ledger": 6430950,
  "next_index": 8,
  "root": "0101010101010101010101010101010101010101010101010101010101010101"
}
```

`network` is SHA-256 of the network passphrase. `ledger` is the last closed ledger that was fully indexed.

### `GET /v1/leaves?from=0&limit=4096`

Leaves by position, in order, at most 4096. `from` equal to `next_index` gives an empty list; beyond it is `out_of_range`.

```json LeavesResponse
{
  "from": 6,
  "leaves": [
    "0404040404040404040404040404040404040404040404040404040404040404",
    "0505050505050505050505050505050505050505050505050505050505050505"
  ]
}
```

### `GET /v1/events?from=0&limit=256`

Pool events whose first leaf is at or after `from`, in order, at most 256. Envelopes are part of transfer events, so there is no request that names one envelope. Clients download everything and never ask for selected positions.

```json EventsResponse
{
  "next_index": 8,
  "events": [
    {
      "first_leaf": 0,
      "ledger": 6430900,
      "transaction": "0909090909090909090909090909090909090909090909090909090909090909",
      "operation": "deposit",
      "asset": 1,
      "amount": "5000000",
      "inner": "0606060606060606060606060606060606060606060606060606060606060606",
      "commitment": "0404040404040404040404040404040404040404040404040404040404040404"
    },
    {
      "first_leaf": 1,
      "ledger": 6430901,
      "transaction": "0909090909090909090909090909090909090909090909090909090909090909",
      "operation": "transfer",
      "nullifiers": [
        "0202020202020202020202020202020202020202020202020202020202020202",
        "0303030303030303030303030303030303030303030303030303030303030303"
      ],
      "commitments": [
        "0404040404040404040404040404040404040404040404040404040404040404",
        "0505050505050505050505050505050505050505050505050505050505050505"
      ],
      "envelopes": [
        "aaaaaa",
        "bbbbbb"
      ]
    },
    {
      "first_leaf": 3,
      "ledger": 6430903,
      "transaction": "0909090909090909090909090909090909090909090909090909090909090909",
      "operation": "withdraw",
      "nullifiers": [
        "0202020202020202020202020202020202020202020202020202020202020202",
        "0303030303030303030303030303030303030303030303030303030303030303"
      ],
      "commitments": [
        "0404040404040404040404040404040404040404040404040404040404040404",
        "0505050505050505050505050505050505050505050505050505050505050505"
      ],
      "asset": 1,
      "withdrawal": "5000000",
      "fee": "10000",
      "recipient": "GADAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDANWXK"
    },
    {
      "first_leaf": 5,
      "ledger": 6430905,
      "transaction": "0909090909090909090909090909090909090909090909090909090909090909",
      "operation": "swap",
      "nullifiers": [
        "0202020202020202020202020202020202020202020202020202020202020202",
        "0303030303030303030303030303030303030303030303030303030303030303"
      ],
      "commitments": [
        "0404040404040404040404040404040404040404040404040404040404040404",
        "0505050505050505050505050505050505050505050505050505050505050505",
        "0606060606060606060606060606060606060606060606060606060606060606"
      ],
      "asset_in": 1,
      "asset_out": 2,
      "withdrawal": "5000000",
      "fee": "10000",
      "got": "4950000",
      "inner_out": "0707070707070707070707070707070707070707070707070707070707070707"
    }
  ]
}
```

`next_index` is the indexer's own tree length, so the client knows when it has everything. Transfers and withdrawals add two leaves, swaps three, deposits one. Events come from the contract events `deposit`, `transfer`, `withdraw` and `swap`; `first_leaf` is their `first_index`.
