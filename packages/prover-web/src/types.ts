export interface NoteInput {
  readonly kind: "note";
  readonly spendKey: Uint8Array;
  readonly nullifierKey: Uint8Array;
  readonly blinding: Uint8Array;
  readonly value: bigint;
  readonly leafIndex: number;
  readonly siblings: readonly Uint8Array[];
}

export interface DummyInput {
  readonly kind: "dummy";
}

export type SpendInput = NoteInput | DummyInput;

export interface SpendOutput {
  readonly owner: Uint8Array;
  readonly value: bigint;
  readonly blinding: Uint8Array;
}

export interface SpendWitness {
  readonly inputs: readonly [SpendInput, SpendInput];
  readonly outputs: readonly [SpendOutput, SpendOutput];
  readonly root: Uint8Array;
  readonly withdrawal: bigint;
  readonly asset: number;
  readonly binding: Uint8Array;
}

export interface SpendProof {
  readonly proof: Uint8Array;
  readonly publicValues: Uint8Array;
  readonly nullifiers: readonly [Uint8Array, Uint8Array];
  readonly commitments: readonly [Uint8Array, Uint8Array];
  readonly publicAsset: number;
}

export type ProverRequest =
  | { readonly id: number; readonly kind: "prove"; readonly witness: SpendWitness }
  | {
      readonly id: number;
      readonly kind: "verify";
      readonly publicValues: Uint8Array;
      readonly proof: Uint8Array;
    };

export type ProverResponse =
  | { readonly id: number; readonly kind: "proved"; readonly result: SpendProof }
  | { readonly id: number; readonly kind: "verified" }
  | { readonly id: number; readonly kind: "failed"; readonly message: string; readonly isFatal: boolean };
