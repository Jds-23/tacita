import { type Keypair, Networks, TransactionBuilder } from "@stellar/stellar-sdk";
import { fixtureAccount } from "./account";

const REQUEST = "FREIGHTER_EXTERNAL_MSG_REQUEST";
const RESPONSE = "FREIGHTER_EXTERNAL_MSG_RESPONSE";

interface ExtensionRequest {
  readonly source: string;
  readonly messageId: number;
  readonly type: string;
  readonly transactionXdr?: string;
}

function answer(request: ExtensionRequest, account: Keypair): object {
  switch (request.type) {
    case "REQUEST_CONNECTION_STATUS":
      return { isConnected: true };
    case "REQUEST_ACCESS":
      return { publicKey: account.publicKey() };
    case "REQUEST_NETWORK_DETAILS":
      return { networkDetails: { network: "TESTNET", networkUrl: "", networkPassphrase: Networks.TESTNET } };
    case "SUBMIT_TRANSACTION": {
      const transaction = TransactionBuilder.fromXDR(request.transactionXdr ?? "", Networks.TESTNET);
      transaction.sign(account);
      return { signedTransaction: transaction.toXDR(), signerAddress: account.publicKey() };
    }
    default:
      return { apiError: { code: -1, message: `the fixture extension does not support ${request.type}` } };
  }
}

export function installFixtureExtension(): void {
  const account = fixtureAccount;
  window.addEventListener("message", ({ data, source }: MessageEvent<ExtensionRequest | undefined>) => {
    if (source !== window || data?.source !== REQUEST) return;
    window.postMessage({ source: RESPONSE, messagedId: data.messageId, ...answer(data, account) }, window.location.origin);
  });
}
