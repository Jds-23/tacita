import type { SignRequest } from "../../../connect/src/protocol";
import type { DisposableAccount } from "../wallet/protocol";

export interface Detail {
  readonly label: string;
  readonly value: string;
  readonly isNotable?: boolean;
}

export interface ContractCall {
  readonly contract: string;
  readonly name: string;
  readonly plain: string | undefined;
  readonly arguments: readonly string[];
  readonly asks: readonly string[];
  readonly calls: readonly ContractCall[];
}

export interface Step {
  readonly title: string;
  readonly plain: readonly string[] | undefined;
  readonly details: readonly Detail[];
  readonly calls: readonly ContractCall[];
  readonly danger: string | undefined;
}

export interface Review {
  readonly address: string;
  readonly fee: string | undefined;
  readonly details: readonly Detail[];
  readonly steps: readonly Step[];
}

export interface SigningApi {
  review(request: SignRequest): Promise<Review>;
  sign(request: SignRequest): Promise<string>;
}

export interface BorrowerApi extends SigningApi {
  address(): Promise<string>;
}

export interface SignerApi extends SigningApi {
  hasWallet(): Promise<boolean>;
  unlock(passphrase: string): Promise<readonly DisposableAccount[]>;
  accounts(): Promise<readonly DisposableAccount[]>;
}
