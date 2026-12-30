import type { Loan } from "../connect/channel";

let borrower: Worker | undefined;

export function endLoan(): void {
  borrower?.terminate();
  borrower = undefined;
}

export async function startLoan(key: Uint8Array<ArrayBuffer>, port: MessagePort): Promise<void> {
  endLoan();
  const worker = new Worker(new URL("../connect/borrower.ts", import.meta.url), { type: "module" });
  borrower = worker;
  try {
    await new Promise<void>((resolve, reject) => {
      worker.onmessage = () => resolve();
      worker.onerror = () => reject(new Error("the signer for this account could not start"));
      worker.postMessage({ key, port } satisfies Loan, [key.buffer, port]);
    });
  } catch (error) {
    endLoan();
    throw error;
  }
}
