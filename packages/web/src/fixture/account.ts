import { Keypair } from "@stellar/stellar-sdk";

const SEED_BYTES = 32;
const SEED_FILL = 7;

export const fixtureAccount = Keypair.fromRawEd25519Seed(new Uint8Array(SEED_BYTES).fill(SEED_FILL));
