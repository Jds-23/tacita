import type { SignerApi } from "./api";

export class InvalidRequest extends Error {}

export type SignerMethod = keyof SignerApi;

export interface SignerRequest {
  readonly id: number;
  readonly method: SignerMethod;
  readonly parameters: unknown[];
}

export type SignerResponse =
  | { readonly id: number; readonly kind: "done"; readonly value: unknown }
  | { readonly id: number; readonly kind: "failed"; readonly message: string; readonly isInvalid: boolean };
