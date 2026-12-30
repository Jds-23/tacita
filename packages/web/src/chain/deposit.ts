import { Address, Contract, nativeToScVal, xdr } from "@stellar/stellar-sdk";
import { assetById, contracts } from "../config";
import type { DepositCall } from "../wasm/client_wasm.js";

export const poolDeposit = (owner: string, { asset, amount, inner }: DepositCall): xdr.Operation =>
  new Contract(contracts.pool).call(
    "deposit",
    new Address(owner).toScVal(),
    nativeToScVal(asset, { type: "u32" }),
    nativeToScVal(BigInt(amount), { type: "u64" }),
    xdr.ScVal.scvBytes(Uint8Array.from(inner.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16))),
  );

export const paymentToPool = (owner: string, { asset, amount }: DepositCall): xdr.Operation =>
  new Contract(assetById(asset).contract).call(
    "transfer",
    new Address(owner).toScVal(),
    new Address(contracts.pool).toScVal(),
    nativeToScVal(BigInt(amount), { type: "i128" }),
  );
