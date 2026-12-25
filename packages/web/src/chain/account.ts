import { getNetworkDetails, isConnected, requestAccess, signTransaction } from "@stellar/varial-sdk";
import { network } from "../config";
import { NotLanded } from "../errors";

export const WALLET_NAME = "Varial";
export const WALLET_FORMER_NAME = "Freighter";
export const WALLET_URL = "https://www.varialwallet.com";

export class WalletMissing extends Error {
  constructor() {
    super(`${WALLET_NAME} (formerly ${WALLET_FORMER_NAME}) was not found in this browser.`);
  }
}

async function checkNetwork(): Promise<void> {
  const details = await getNetworkDetails();
  if (details.error) throw new Error(details.error.message);
  if (details.networkPassphrase !== network.passphrase) {
    throw new Error(`${WALLET_NAME} is on another network. Switch it to Test Net and try again.`);
  }
}

export async function connectAccount(): Promise<string> {
  if (!(await isConnected()).isConnected) throw new WalletMissing();
  const access = await requestAccess();
  if (access.error || !access.address) throw new Error(access.error?.message ?? `${WALLET_NAME} did not share an account.`);
  await checkNetwork();
  return access.address;
}

export async function signWithAccount(envelope: string, address: string): Promise<string> {
  await checkNetwork();
  const signed = await signTransaction(envelope, { networkPassphrase: network.passphrase, address });
  if (signed.error) throw new NotLanded(`${WALLET_NAME}: ${signed.error.message}`);
  if (signed.signerAddress && signed.signerAddress !== address) {
    throw new NotLanded(`${WALLET_NAME} signed with a different account. Nothing was sent.`);
  }
  return signed.signedTxXdr;
}
