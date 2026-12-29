export const PROTOCOL = "tacita-connect/1";
export const WALLET_URL = "https://tacita.joydeeeep.com/connect.html";
export const TESTNET_PASSPHRASE = "Test SDF Network ; September 2015";

export const ErrorCode = { internal: -1, invalid: -3, declined: -4 } as const;
export type ErrorCode = (typeof ErrorCode)[keyof typeof ErrorCode];

export interface ConnectRequest {
  readonly kind: "connect";
}

export interface SignRequest {
  readonly kind: "transaction" | "authEntry";
  readonly xdr: string;
  readonly address: string;
  readonly networkPassphrase: string;
}

export type Request = ConnectRequest | SignRequest;

export interface Failure {
  readonly code: ErrorCode;
  readonly message: string;
}

export type Outcome =
  | { readonly kind: "connected"; readonly address: string }
  | { readonly kind: "signed"; readonly xdr: string; readonly address: string }
  | { readonly kind: "failed"; readonly error: Failure };

export interface RequestMessage {
  readonly protocol: typeof PROTOCOL;
  readonly type: "request";
  readonly id: string;
  readonly request: Request;
}

export type PopupMessage =
  | { readonly protocol: typeof PROTOCOL; readonly type: "ready" }
  | { readonly protocol: typeof PROTOCOL; readonly type: "answer"; readonly id: string; readonly outcome: Outcome };
