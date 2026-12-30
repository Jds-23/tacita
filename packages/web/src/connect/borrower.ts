import { Keypair } from "@stellar/stellar-sdk";
import { signEnvelope, signPreimage } from "../wallet/signing";
import type { BorrowerApi } from "./api";
import { type Loan, serve } from "./channel";
import { decodeRequest } from "./decode";

interface BorrowerScope {
  onmessage: ((event: MessageEvent<Loan>) => void) | null;
  postMessage(message: null): void;
}

const handlersFor = (keypair: Keypair): BorrowerApi => ({
  address: async () => keypair.publicKey(),
  review: async (request) => decodeRequest(request).review,
  sign: async (request) => {
    const decoded = decodeRequest(request);
    if (decoded.review.address !== keypair.publicKey()) throw new Error("this account is not the connected one");
    return decoded.kind === "transaction" ? signEnvelope(keypair, decoded.envelope) : signPreimage(keypair, decoded.preimage);
  },
});

const scope = globalThis as unknown as BorrowerScope;
scope.onmessage = ({ data: { key, port } }) => {
  scope.onmessage = null;
  serve(handlersFor(Keypair.fromRawEd25519Seed(key.slice())), port);
  key.fill(0);
  scope.postMessage(null);
};
