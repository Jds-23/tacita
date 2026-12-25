import init, { SpendRequest, verify } from "./wasm/browser.js";
import type { ProverRequest, ProverResponse, SpendProof, SpendWitness } from "./types.js";

const DIGEST_BYTES = 32;

interface WorkerScope {
  onmessage: ((event: MessageEvent<ProverRequest>) => void) | null;
  postMessage(message: ProverResponse, transfer: Transferable[]): void;
}

const scope = globalThis as unknown as WorkerScope;
const ready = init();

function concatenate(parts: readonly Uint8Array[]): Uint8Array {
  const joined = new Uint8Array(parts.reduce((length, part) => length + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    joined.set(part, offset);
    offset += part.length;
  }
  return joined;
}

function halves(bytes: Uint8Array): [Uint8Array, Uint8Array] {
  return [bytes.slice(0, DIGEST_BYTES), bytes.slice(DIGEST_BYTES)];
}

function prove(witness: SpendWitness): SpendProof {
  const request = new SpendRequest(witness.root, witness.withdrawal, witness.asset, witness.binding);
  for (const input of witness.inputs) {
    if (input.kind === "dummy") {
      request.addDummy();
    } else {
      const siblings = concatenate(input.siblings);
      request.addNote(
        input.spendKey,
        input.nullifierKey,
        input.blinding,
        input.value,
        input.leafIndex,
        siblings,
      );
    }
  }
  for (const output of witness.outputs) {
    request.addOutput(output.owner, output.value, output.blinding);
  }
  const result = request.prove();
  try {
    return {
      proof: result.proof,
      publicValues: result.publicValues,
      nullifiers: halves(result.nullifiers),
      commitments: halves(result.commitments),
      publicAsset: result.publicAsset,
    };
  } finally {
    result.free();
  }
}

scope.onmessage = async ({ data }) => {
  const { id } = data;
  try {
    await ready;
    if (data.kind === "prove") {
      const result = prove(data.witness);
      scope.postMessage({ id, kind: "proved", result }, [result.proof.buffer as ArrayBuffer]);
    } else {
      verify(data.publicValues, data.proof);
      scope.postMessage({ id, kind: "verified" }, []);
    }
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    const isFatal = error instanceof WebAssembly.RuntimeError;
    scope.postMessage({ id, kind: "failed", message, isFatal }, []);
  }
};
