import { poolConfig } from "../config";
import { ACCOUNTS_RECORD, AccountBook } from "../wallet/accounts";
import { readRecord } from "../wallet/storage";
import { type Sealed, VAULT_RECORD, type Vault, openVault, unseal } from "../wallet/vault";
import init, { Accounts } from "../wasm/client_wasm.js";
import type { SignerApi } from "./api";
import { type ServingLine, serve } from "./channel";
import { decodeRequest } from "./decode";

interface Session {
  readonly root: Accounts;
  readonly key: CryptoKey;
}

let session: Session | undefined;

async function accountCount(key: CryptoKey): Promise<number> {
  const saved = await readRecord<Sealed>(ACCOUNTS_RECORD);
  if (!saved) return 0;
  try {
    return Number(await unseal(key, ACCOUNTS_RECORD, saved));
  } catch {
    throw new Error("the wallet in this browser has changed, unlock it again");
  }
}

async function currentBook(): Promise<AccountBook> {
  if (!session) throw new Error("the wallet is locked");
  return new AccountBook(session.root, await accountCount(session.key));
}

const handlers: SignerApi = {
  hasWallet: async () => (await readRecord(VAULT_RECORD)) !== undefined,
  unlock: async (passphrase) => {
    const vault = await readRecord<Vault>(VAULT_RECORD);
    if (!vault) throw new Error("there is no wallet in this browser");
    const { seed, key } = await openVault(vault, passphrase);
    session?.root.free();
    session = { root: Accounts.fromSeed(poolConfig, seed), key };
    return (await currentBook()).list();
  },
  accounts: async () => (await currentBook()).list(),
  review: async (request) => decodeRequest(request).review,
  sign: async (request) => {
    const book = await currentBook();
    const decoded = decodeRequest(request);
    const { address } = decoded.review;
    return decoded.kind === "transaction" ? book.sign(address, decoded.envelope) : book.signAuthorization(address, decoded.preimage);
  },
};

serve(handlers, globalThis as unknown as ServingLine, init());
