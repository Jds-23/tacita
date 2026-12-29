import type { SignRequest } from "../../../connect/src/protocol";
import type { DisposableAccount } from "../wallet/protocol";

export interface Detail {
  readonly label: string;
  readonly value: string;
}

export interface ContractCall {
  readonly contract: string;
  readonly name: string;
  readonly arguments: readonly string[];
  readonly asks: readonly string[];
  readonly calls: readonly ContractCall[];
}

export interface Step {
  readonly title: string;
  readonly details: readonly Detail[];
  readonly calls: readonly ContractCall[];
  readonly danger: string | undefined;
}

export interface Review {
  readonly address: string;
  readonly details: readonly Detail[];
  readonly steps: readonly Step[];
}

export interface SignerApi {
  hasWallet(): Promise<boolean>;
  unlock(passphrase: string): Promise<readonly DisposableAccount[]>;
  accounts(): Promise<readonly DisposableAccount[]>;
  review(request: SignRequest): Promise<Review>;
  sign(request: SignRequest): Promise<string>;
}
