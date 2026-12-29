import { ErrorCode, TESTNET_PASSPHRASE, TacitaConnect, TacitaConnectError } from "./index.js";
import type { TacitaConnectOptions } from "./index.js";

export const TACITA_ID = "tacita";

const PRODUCT_URL = "https://tacita.joydeeeep.com";
const PRODUCT_ICON =
  "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%2032%2032%22%3E%3Crect%20x%3D%222%22%20y%3D%226%22%20width%3D%2228%22%20height%3D%2220%22%20rx%3D%223%22%20fill%3D%22%232f45b8%22%2F%3E%3Cpath%20d%3D%22M2%209l14%209%2014-9%22%20fill%3D%22none%22%20stroke%3D%22%23fff%22%20stroke-width%3D%222%22%2F%3E%3Crect%20x%3D%226%22%20y%3D%2218%22%20width%3D%229%22%20height%3D%225%22%20rx%3D%221%22%20fill%3D%22%23ffd9c2%22%2F%3E%3C%2Fsvg%3E";

export interface ModuleSignOptions {
  networkPassphrase?: string;
  address?: string;
  path?: string;
}

export interface ModuleInterface {
  moduleType: any;
  productId: string;
  productName: string;
  productUrl: string;
  productIcon: string;
  isAvailable(): Promise<boolean>;
  getAddress(params?: { path?: string; skipRequestAccess?: boolean }): Promise<{ address: string }>;
  signTransaction(xdr: string, options?: ModuleSignOptions): Promise<{ signedTxXdr: string; signerAddress?: string }>;
  signAuthEntry(authEntry: string, options?: ModuleSignOptions): Promise<{ signedAuthEntry: string; signerAddress?: string }>;
  signMessage(message: string, options?: ModuleSignOptions): Promise<{ signedMessage: string; signerAddress?: string }>;
  getNetwork(): Promise<{ network: string; networkPassphrase: string }>;
  disconnect(): Promise<void>;
}

export class TacitaModule implements ModuleInterface {
  readonly moduleType: any = "HOT_WALLET";
  readonly productId = TACITA_ID;
  readonly productName = "Tacita";
  readonly productUrl = PRODUCT_URL;
  readonly productIcon = PRODUCT_ICON;
  readonly #wallet: TacitaConnect;

  constructor(options?: TacitaConnectOptions) {
    this.#wallet = new TacitaConnect(options);
  }

  async isAvailable(): Promise<boolean> {
    return typeof window !== "undefined";
  }

  async getAddress(params?: { path?: string; skipRequestAccess?: boolean }): Promise<{ address: string }> {
    if (!params?.skipRequestAccess) return this.#wallet.connect();
    const address = this.#wallet.address;
    if (address === undefined) throw new TacitaConnectError(ErrorCode.invalid, "No Tacita account is connected.");
    return { address };
  }

  async signTransaction(xdr: string, options?: ModuleSignOptions): Promise<{ signedTxXdr: string; signerAddress: string }> {
    return this.#wallet.signTransaction(xdr, options);
  }

  async signAuthEntry(authEntry: string, options?: ModuleSignOptions): Promise<{ signedAuthEntry: string; signerAddress: string }> {
    return this.#wallet.signAuthEntry(authEntry, options);
  }

  async signMessage(): Promise<{ signedMessage: string; signerAddress: string }> {
    throw new TacitaConnectError(ErrorCode.invalid, "Tacita does not support signing messages.");
  }

  async getNetwork(): Promise<{ network: string; networkPassphrase: string }> {
    return { network: "TESTNET", networkPassphrase: TESTNET_PASSPHRASE };
  }

  async disconnect(): Promise<void> {
    this.#wallet.disconnect();
  }
}
