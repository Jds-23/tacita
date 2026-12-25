# Prior art and hackathon rules

Checked 25 December 2026. "Verified" means read in a primary source: repository, official page or chain RPC. "Project claim" means the project says so and it was not checked independently.

## Verdict

**The broad novelty claim is false.** Do not say "first post-quantum shielded pool on Stellar".

[Gloam on Stellar](https://github.com/gloamlabs/gloam-stellar) already has a testnet pool that checks hash-based proofs, with XLM and USDC, private sends, payroll, a relay and a web app. Its [SUBMISSION.md](https://github.com/gloamlabs/gloam-stellar/blob/HEAD/SUBMISSION.md) is titled as a draft entry for this same hackathon.

| Claim | Status |
|---|---|
| First PQ shielded pool on any chain | False |
| First PQ private swap on any chain | False: Gloam's EVM routers |
| First hash-proof shielded pool on Stellar | False: Gloam |
| First ML-KEM encrypted notes on Stellar | False: Nethermind and Gloam |
| First private swap on Stellar | False: Wisp, ozky, ZKELLA and others |
| First private swap on Stellar settled by hash-based proofs | No counterexample found. Usable only with "to our knowledge" and a date |

Safe wording, once it is built and shown on testnet:

> To our knowledge (25 December 2026), the first private swap on Stellar whose pool proofs use no pairing or elliptic curve. The trader is hidden; the pair, amounts and time are public.

Two reasons it may still fail. Hackathon submissions are [set private by the organizer](https://dorahacks.io/hackathon/stellar-hacks-full-orbit/detail), so rival entries cannot be searched. Gloam already runs the same idea on EVM and could port it. Recheck its repository just before submitting.

## Gloam, the closest project

**Stellar**
- Verified on testnet RPC: vault `CDFAOUIUALKTSGAS67YK67QQIEIMRRGRMC7RMBMW3QQPLJD4656CNJ5X` is active, with at least 100 events. Its deployment is in ledger 6405575.
- Verified in the repository: no swap, exchange or adapter code. Searched Rust and Markdown on 25 December.
- No mainnet deployment and no external review, by its own statement.
- Proof system: Spartan-style sumchecks with a Ligero-style Reed-Solomon commitment over the BN254 scalar field, Keccak transcript. No curve operations. [Design](https://github.com/gloamlabs/gloam/blob/HEAD/packages/pq-prover/DESIGN.md).
- It states 100.62 classical bits for transfer and unshield. It also says its concrete quantum bound "has not been worked out".

| Published by Gloam | Proof | CPU | Transactions |
|---|---|---|---|
| Shield | 60,960 B | 188.7M | 1 |
| Private send | 152,800 B | 3.3M + 316M | 2 |
| Cash out | 150,528 B | 3.1M + 311M | 2 |

- Design gap we can improve: the note secret is chosen by the sender, so the sender can take the money back until the recipient re-spends it. Our notes have a recipient-only key.
- Licence: the [main repository](https://github.com/gloamlabs/gloam) is MIT. The Stellar repository has no LICENSE file, but its Cargo manifests declare MIT. Get that clarified before copying from it.

**EVM**
- Project claim: [hash-based vaults on every EVM mainnet it supports](https://github.com/gloamlabs/gloam/blob/HEAD/app/src/app/blog/private-after-quantum/page.tsx) since 9 December 2026.
- Its [AGENTS.md](https://github.com/gloamlabs/gloam/blob/HEAD/AGENTS.md) lists private-swap routers bound to those vaults, deployed 11 December. The swap goes from the private balance, through a one-time escrow, to a public DEX and back. Pair and amounts are public.
- Verified: the listed Base router `0x5a247cA472021d3C1DB876795072C71F459053f0` has contract code. Not verified: that a swap has gone through it, or the routers on other chains.

## The other Stellar projects named in the brief

| Project | Proofs | Swap | Status and notes |
|---|---|---|---|
| [Nethermind Stellar Private Payments](https://github.com/NethermindEth/stellar-private-payments) | Circom Groth16, BN254. Open PRs move the default to BLS12-381 ([#864](https://github.com/NethermindEth/stellar-private-payments/pull/864), [#869](https://github.com/NethermindEth/stellar-private-payments/pull/869), [#870](https://github.com/NethermindEth/stellar-private-payments/pull/870)) | None found | Apache-2.0, unaudited testnet preview. Notes already use X-Wing (ML-KEM-768 + X25519). Its [readiness page](https://github.com/NethermindEth/stellar-private-payments/blob/HEAD/docs/src/pq-readiness.md) says it is not yet PQ ready, because Groth16 can be forged |
| [Vayyl](https://github.com/SATISH-JALAN/Vayyl) | Groth16, BN254 | None found | Says mainnet since July 2026; ECDH note discovery |
| [ZKELLA](https://github.com/ZKELLA-org/zkella) | Groth16, BN254 | Commit-reveal, relayer-funded | Testnet; Pedersen commitments |
| [Wisp](https://communityfund.stellar.org/submissions/recQawdutm7mQH5U4) ([docs](https://docs-wisp.veru.fi)) | Noir UltraHonk, BN254 | Soroswap, DeFindex and Blend adapters; two transactions | More than a pitch: says it runs on testnet. SCF result was Not Awarded |
| [ozky](https://github.com/xavio2495/ozky) | Noir UltraHonk, BN254 | Shielded AMM inside the pool | Testnet |

The belief that these rely on BN254 Groth16 or Noir is **correct today**, with Nethermind's move to BLS12-381 pending. None is post-quantum sound.

Other Stellar work, none of it a PQ pool:
- Private swaps on pairing proofs: [Swarp](https://dorahacks.io/build/46560), [XORR](https://github.com/nickthelegend/xorr-zk-stellar), [Shroud](https://github.com/edycutjong/shroud), [Argon](https://github.com/argon-stellarhub/zk-core-stellarhub).
- [Ligero on Stellar](https://github.com/ligeroinc/ligero-stellar): hash-based proof, but wrapped in BN254 Groth16 on-chain. Its [SECURITY.md](https://github.com/ligeroinc/ligero-stellar/blob/HEAD/SECURITY.md) admits an earlier version's masking did nothing, so valid proofs were not shown to hide the witness.

## Other chains

| Project | Relevance |
|---|---|
| [ERC-8556 draft](https://github.com/ethereum/ERCs/pull/2362) ([discussion](https://ethereum-magicians.org/t/eip-8556-post-quantum-privacy-pool-for-ethereum/30705)) | PQ privacy pool for Ethereum. Open PR. Draft moved to a proof target above 160 bits. Good review checklist |
| [Orbinum](https://github.com/orbinum/crypto) | Project claim: STARK proofs, X-Wing notes, ML-DSA. Testnet |
| [Neptune Cash](https://neptune.cash/) | Project claim: STARK-based private L1, all primitives PQ |
| [QuantaPay](https://github.com/quantapay/quantapay) | STARK private L1 testnet, ML-KEM-1024. Its advisories include a balance bug from field wraparound |
| [RougeChain](https://docs.rougechain.io/advanced/pqc-cryptography) | Suspended its first version: the prover had no ZK mode and withdrawals were not bound to notes |
| [Starknet privacy pool](https://docs.avnu.fi/docs/privacy/private-swap.md) | Private swap with an "open note" whose amount is filled after execution. Same pattern as ours. PQ status of its note encryption not established |

## Hackathon rules

Official pages: [detail](https://dorahacks.io/hackathon/stellar-hacks-full-orbit/detail), [rules](https://dorahacks.io/hackathon/stellar-hacks-full-orbit/rules), [ideas](https://dorahacks.io/hackathon/stellar-hacks-full-orbit/ideas), [resources](https://dorahacks.io/hackathon/stellar-hacks-full-orbit/resources).

- **Window:** 14 December to 29 December 2026, 15:00 UTC-5 (20:00 UTC).
- **Tracks:** none. **Prizes:** $10,000 in XLM: 3,000 / 2,000 / 1,250 / 1,000 / 750, then five of 400.
- **Judging:** Working product 30, Innovation 25, Market fit 25, Code quality 20. Ties go to Working product.
- **Proof of claims:** "Claims the judges can't confirm count as not done." Judges clone, build and run.
- **Originality:** the ideas page lists shielded pools as already built "a lot". They can win, but are judged against what exists. It also says a working mild project beats an unfinished moonshot.

**Private code:** not eligible. The repository must be public and open source at the deadline, with a README that states what is mocked or unfinished, and run on testnet or mainnet with contract IDs or transaction hashes.

**Pre-existing code:** allowed under its licence if disclosed honestly. "Only work done during the submission period is scored." The orbit-vault work dates from 18-19 December, so it falls inside the window. Forked or vendored Nethermind or Gloam code earns no score of its own, and hiding it risks disqualification.

## Gaps in this review

- Private hackathon submissions could not be seen.
- ePrint blocks automated reading. Papers are cited from abstracts, publisher pages or other sources, not read in full.
- Project claims about mainnet use, audits and performance were not independently tested except where marked verified.
