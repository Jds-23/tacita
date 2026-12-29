import { Keypair, TransactionBuilder, hash, type xdr } from "@stellar/stellar-sdk";
import { network } from "../config";
import type { Accounts } from "../wasm/client_wasm.js";
import type { DisposableAccount } from "./protocol";

export const ACCOUNTS_RECORD = `accounts/${network.id}`;
const UNUSED_LIMIT = 20;
const SIGNATURE_BYTES = 64;

export type AuthorizationPreimage = Extract<
  xdr.HashIdPreimage,
  { readonly type: "envelopeTypeSorobanAuthorization" | "envelopeTypeSorobanAuthorizationWithAddress" }
>;

export class AccountBook {
  readonly #root: Accounts;
  readonly #addresses: string[] = [];
  #count: number;

  constructor(root: Accounts, count: number) {
    this.#root = root;
    this.#count = count;
  }

  get count(): number {
    return this.#count;
  }

  list(): DisposableAccount[] {
    return Array.from({ length: this.#count }, (_, index) => ({ index, address: this.#address(index) }));
  }

  discover(paid: ReadonlySet<string>): boolean {
    const known = this.#count;
    for (let index = known; index < this.#count + UNUSED_LIMIT; index += 1) {
      if (paid.has(this.#address(index))) this.#count = index + 1;
    }
    return this.#count > known;
  }

  add(paid: ReadonlySet<string>): void {
    const lastPaid = this.list().findLastIndex(({ address }) => paid.has(address));
    if (this.#count - (lastPaid + 1) >= UNUSED_LIMIT) throw new Error("use one of your unfunded accounts first");
    this.#count += 1;
  }

  sign(address: string, envelope: string): string {
    const transaction = TransactionBuilder.fromXDR(envelope, network.passphrase);
    const keypair = this.#keypair(this.#indexOf(address));
    const digest = transaction.hash();
    const isSigned = transaction.signatures.some(({ signature }) => signature.value.length === SIGNATURE_BYTES && keypair.verify(digest, signature.value));
    if (!isSigned) transaction.sign(keypair);
    return transaction.toXDR();
  }

  signAuthorization(address: string, preimage: AuthorizationPreimage): string {
    const signature = this.#keypair(this.#indexOf(address)).sign(hash(preimage.toXdr()));
    return btoa(String.fromCharCode(...signature));
  }

  secret(address: string): string {
    return this.#keypair(this.#indexOf(address)).secret();
  }

  #indexOf(address: string): number {
    const index = this.list().findIndex((account) => account.address === address);
    if (index < 0) throw new Error("this account does not belong to this wallet");
    return index;
  }

  #address(index: number): string {
    return (this.#addresses[index] ??= this.#keypair(index).publicKey());
  }

  #keypair(index: number): Keypair {
    return Keypair.fromRawEd25519Seed(this.#root.secret(index));
  }
}
