import type { Outcome, Request } from "../../../connect/src/protocol";

export type Trust = "checked" | "verified" | "unverified" | "mismatch" | "scam";

export interface Asker {
  readonly origin: string;
  readonly name: string | undefined;
  readonly trust: Trust;
}

export interface OpenRequest {
  readonly id: string;
  readonly request: Request;
}

export interface SourceState {
  readonly asker: Asker | undefined;
  readonly open: OpenRequest | undefined;
}

export interface RequestSource<State extends SourceState = SourceState> {
  readonly subscribe: (listener: () => void) => () => void;
  readonly state: () => State;
  answer(id: string, outcome: Outcome): void;
}

export type RemotePhase =
  | { readonly kind: "idle"; readonly problem: string | undefined; readonly isLate: boolean }
  | { readonly kind: "pairing" }
  | { readonly kind: "linked" }
  | { readonly kind: "ended"; readonly reason: string };

export interface RemoteState extends SourceState {
  readonly phase: RemotePhase;
}

export interface RemoteSource extends RequestSource<RemoteState> {
  pair(uri: string): Promise<void>;
  close(): void;
}
