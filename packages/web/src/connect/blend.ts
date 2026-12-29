import { scValToNative, type xdr } from "@stellar/stellar-sdk";
import { formatUnits } from "../amount";
import { assets, blendPools } from "../config";
import { plainAddress } from "./values";

const SUBMISSIONS: ReadonlySet<string> = new Set(["submit", "submit_with_allowance"]);
const PARTIES = 3;
const BORROW = 4;
const ACTIONS: ReadonlyMap<number, (amount: string) => string> = new Map([
  [0, (amount) => `Supply ${amount}`],
  [1, (amount) => `Withdraw at most ${amount}`],
  [2, (amount) => `Supply ${amount} as collateral`],
  [3, (amount) => `Withdraw at most ${amount} of collateral`],
  [BORROW, (amount) => `Borrow ${amount}`],
  [5, (amount) => `Repay at most ${amount}`],
]);

export interface BlendReading {
  readonly requests: readonly string[];
  readonly isBorrowing: boolean;
  readonly involvesOthers: boolean;
}

function describeRequest(value: unknown): string {
  const { address, amount, request_type: type } = (value ?? {}) as Record<string, unknown>;
  const action = typeof type === "number" ? ACTIONS.get(type) : undefined;
  if (!action || typeof address !== "string" || typeof amount !== "bigint" || amount < 0n) return "Not a common request, read the arguments";
  const asset = assets.find(({ contract }) => contract === address);
  return action(asset ? `${formatUnits(amount, asset)} ${asset.code}` : `${amount} units of the token ${address}`);
}

export function readBlend({ contractAddress, functionName, args }: xdr.InvokeContractArgs, account: string): BlendReading | undefined {
  if (!blendPools.has(plainAddress(contractAddress)) || !SUBMISSIONS.has(functionName.toString())) return undefined;
  const list = args[PARTIES];
  if (args.length !== PARTIES + 1 || list?.type !== "scvVec") return undefined;
  const requests = scValToNative(list) as unknown;
  if (!Array.isArray(requests)) return undefined;
  return {
    requests: requests.map(describeRequest),
    isBorrowing: requests.some((request) => (request as { request_type?: unknown } | null)?.request_type === BORROW),
    involvesOthers: args.slice(0, PARTIES).some((party) => party.type !== "scvAddress" || plainAddress(party.address) !== account),
  };
}
