import { scValToNative, type xdr } from "@stellar/stellar-sdk";
import { formatUnits } from "../amount";
import { assets, blendPools } from "../config";
import { plainAddress } from "./values";

interface RequestCall {
  readonly parties: readonly number[];
  readonly requests: number;
  readonly isLoan: boolean;
}

const SUBMISSION: RequestCall = { parties: [0, 1, 2], requests: 3, isLoan: false };
const CALLS: ReadonlyMap<string, RequestCall> = new Map([
  ["submit", SUBMISSION],
  ["submit_with_allowance", SUBMISSION],
  ["flash_loan", { parties: [0], requests: 2, isLoan: true }],
]);
const WITHDRAW_COLLATERAL = 3;
const BORROW = 4;
const ACTIONS: ReadonlyMap<number, (amount: string) => string> = new Map([
  [0, (amount) => `Supply ${amount}`],
  [1, (amount) => `Withdraw at most ${amount}`],
  [2, (amount) => `Supply ${amount} as collateral`],
  [WITHDRAW_COLLATERAL, (amount) => `Withdraw at most ${amount} of collateral`],
  [BORROW, (amount) => `Borrow ${amount}`],
  [5, (amount) => `Repay at most ${amount}`],
]);

export const BlendRisk = {
  borrowing: "This borrows from Blend. If the collateral loses value, others can take it to repay the loan.",
  collateral: "This takes collateral out of Blend. If a loan is open, others may be able to take the rest.",
  otherParty: "In Blend, another address pays, owns the position or receives the tokens.",
  uncommon: "This asks Blend for something uncommon that can take on a debt. Approve only if you understand the arguments.",
} as const;

export interface BlendReading {
  readonly asks: readonly string[];
  readonly risks: readonly string[];
  readonly isClear: boolean;
}

const UNREADABLE: BlendReading = { asks: ["Something this wallet cannot explain"], risks: [BlendRisk.uncommon], isClear: false };

function readRequest(value: unknown): BlendReading {
  const { address, amount, request_type: type } = (value ?? {}) as Record<string, unknown>;
  const action = typeof type === "number" ? ACTIONS.get(type) : undefined;
  if (!action || typeof address !== "string" || typeof amount !== "bigint" || amount < 0n) return UNREADABLE;
  const asset = assets.find(({ contract }) => contract === address);
  const risks = type === BORROW ? [BlendRisk.borrowing] : type === WITHDRAW_COLLATERAL ? [BlendRisk.collateral] : [];
  return { asks: [action(asset ? `${formatUnits(amount, asset)} ${asset.code}` : `${amount} units of the token ${address}`)], risks, isClear: true };
}

export function readBlend({ contractAddress, functionName, args }: xdr.InvokeContractArgs, account: string): BlendReading | undefined {
  const call = CALLS.get(functionName.toString());
  if (!call || !blendPools.has(plainAddress(contractAddress))) return undefined;
  const list = args[call.requests];
  const requests = list?.type === "scvVec" ? (scValToNative(list) as unknown) : undefined;
  if (args.length !== call.requests + 1 || !Array.isArray(requests)) return UNREADABLE;
  const involvesOthers = call.parties.some((position) => {
    const party = args[position];
    return party?.type !== "scvAddress" || plainAddress(party.address) !== account;
  });
  const readings = requests.map(readRequest);
  return {
    asks: [...(call.isLoan ? ["Take a flash loan"] : []), ...readings.flatMap(({ asks }) => asks)],
    risks: [...(call.isLoan ? [BlendRisk.borrowing] : []), ...readings.flatMap(({ risks }) => risks), ...(involvesOthers ? [BlendRisk.otherParty] : [])],
    isClear: !call.isLoan && !involvesOthers && readings.length > 0 && readings.every(({ isClear }) => isClear),
  };
}
