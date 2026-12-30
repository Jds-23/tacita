import { type Keypair, TransactionBuilder, hash, type xdr } from "@stellar/stellar-sdk";
import { network } from "../config";

const SIGNATURE_BYTES = 64;

export type AuthorizationPreimage = Extract<
  xdr.HashIdPreimage,
  { readonly type: "envelopeTypeSorobanAuthorization" | "envelopeTypeSorobanAuthorizationWithAddress" }
>;

export function signEnvelope(keypair: Keypair, envelope: string): string {
  const transaction = TransactionBuilder.fromXDR(envelope, network.passphrase);
  const digest = transaction.hash();
  const isSigned = transaction.signatures.some(({ signature }) => signature.value.length === SIGNATURE_BYTES && keypair.verify(digest, signature.value));
  if (!isSigned) transaction.sign(keypair);
  return transaction.toXDR();
}

export const signPreimage = (keypair: Keypair, preimage: AuthorizationPreimage): string => btoa(String.fromCharCode(...keypair.sign(hash(preimage.toXdr()))));
