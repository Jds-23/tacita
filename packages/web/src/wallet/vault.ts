export const VAULT_RECORD = "vault";
const KDF_ITERATIONS = 600_000;
const SALT_BYTES = 16;
const NONCE_BYTES = 12;
const KEY_BITS = 256;
const VERSION = 1;

export interface Sealed {
  readonly nonce: Uint8Array<ArrayBuffer>;
  readonly ciphertext: ArrayBuffer;
}

export interface Vault extends Sealed {
  readonly version: number;
  readonly iterations: number;
  readonly salt: Uint8Array<ArrayBuffer>;
}

export class WrongPassphrase extends Error {
  constructor() {
    super("This passphrase does not open the wallet.");
  }
}

const random = (length: number): Uint8Array<ArrayBuffer> => crypto.getRandomValues(new Uint8Array(length));
const encode = (text: string): Uint8Array<ArrayBuffer> => new TextEncoder().encode(text);

async function deriveKey(passphrase: string, salt: Uint8Array<ArrayBuffer>, iterations: number): Promise<CryptoKey> {
  const material = await crypto.subtle.importKey("raw", encode(passphrase.normalize("NFKC")), "PBKDF2", false, ["deriveKey"]);
  return crypto.subtle.deriveKey(
    { name: "PBKDF2", hash: "SHA-256", salt, iterations },
    material,
    { name: "AES-GCM", length: KEY_BITS },
    false,
    ["encrypt", "decrypt"],
  );
}

export async function seal(key: CryptoKey, label: string, text: string): Promise<Sealed> {
  const nonce = random(NONCE_BYTES);
  const ciphertext = await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce, additionalData: encode(label) }, key, encode(text));
  return { nonce, ciphertext };
}

export async function unseal(key: CryptoKey, label: string, sealed: Sealed): Promise<string> {
  const algorithm = { name: "AES-GCM", iv: sealed.nonce, additionalData: encode(label) };
  return new TextDecoder().decode(await crypto.subtle.decrypt(algorithm, key, sealed.ciphertext));
}

const seedLabel = (version: number): string => `seed/v${version}`;

export async function createVault(seed: string, passphrase: string): Promise<{ vault: Vault; key: CryptoKey }> {
  const salt = random(SALT_BYTES);
  const key = await deriveKey(passphrase, salt, KDF_ITERATIONS);
  const sealed = await seal(key, seedLabel(VERSION), seed);
  return { vault: { version: VERSION, iterations: KDF_ITERATIONS, salt, ...sealed }, key };
}

export async function openVault(vault: Vault, passphrase: string): Promise<{ seed: string; key: CryptoKey }> {
  if (vault.version !== VERSION) throw new Error("This wallet was saved by another version of the app.");
  const key = await deriveKey(passphrase, vault.salt, vault.iterations);
  try {
    return { seed: await unseal(key, seedLabel(vault.version), vault), key };
  } catch {
    throw new WrongPassphrase();
  }
}
