import { readFileSync } from "node:fs";
import { webcrypto } from "node:crypto";

const SEED_BYTES = 64;
const PROVE_REPETITIONS = 5;
const verifyRepetitions = Number(process.argv[3] ?? 1);
const { instance } = await WebAssembly.instantiate(readFileSync(process.argv[2]), {});
const { memory, seed_pointer, prove_fixture, verify_fixture } = instance.exports;

for (let repetition = 0; repetition < PROVE_REPETITIONS; repetition += 1) {
  webcrypto.getRandomValues(new Uint8Array(memory.buffer, seed_pointer(), SEED_BYTES));
  const started = performance.now();
  const length = prove_fixture();
  console.log(`wasm prove milliseconds=${(performance.now() - started).toFixed(0)} proof bytes=${length}`);
}
for (let repetition = 0; repetition < verifyRepetitions; repetition += 1) {
  if (verify_fixture() !== 1) throw new Error("wasm verifier rejected a valid proof");
}
console.log(`wasm memory bytes=${memory.buffer.byteLength}`);
