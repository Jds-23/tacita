import { Keypair, Asset as StellarAsset, xdr } from "@stellar/stellar-sdk";
import { useEffect, useState } from "react";
import { onOneServer } from "../../chain/servers";
import { accountState, publicBalance } from "../../chain/stellar";
import { type Asset, assets, nativeAsset } from "../../config";

export type Gap = "reading" | "failed" | "unread";
export type Reading = bigint | Gap;

export interface PublicBalance {
  readonly units: Reading;
  readonly note: string;
}

export interface PublicBalances {
  readonly address: string;
  readonly byAsset: Readonly<Record<number, PublicBalance>>;
}

const NOT_FUNDED = "Account not funded yet";

async function lacksTrustline(owner: string, asset: Asset): Promise<boolean> {
  if (!("issuer" in asset) || typeof asset.issuer !== "string") return false;
  const key = xdr.LedgerKey.trustline(
    new xdr.LedgerKeyTrustLine({
      accountId: Keypair.fromPublicKey(owner).xdrPublicKey(),
      asset: new StellarAsset(asset.code, asset.issuer).toTrustLineXDRObject(),
    }),
  );
  const { entries } = await onOneServer((ask) => ask((server) => server.getLedgerEntries(key)));
  return entries.length === 0;
}

async function read(owner: string, asset: Asset): Promise<PublicBalance> {
  try {
    return { units: await publicBalance(owner, asset), note: "" };
  } catch (error) {
    if (asset.id !== nativeAsset.id && (await lacksTrustline(owner, asset))) return { units: 0n, note: `No ${asset.code} trustline` };
    throw error;
  }
}

async function readAll(owner: string): Promise<PublicBalances["byAsset"]> {
  if (!(await accountState(owner))) return Object.fromEntries(assets.map(({ id }) => [id, { units: 0n, note: NOT_FUNDED }]));
  const entries = await Promise.all(
    assets.map(async (asset) => [asset.id, await read(owner, asset).catch((): PublicBalance => ({ units: "failed", note: "" }))] as const),
  );
  return Object.fromEntries(entries);
}

const uniform = (units: Gap): PublicBalances["byAsset"] => Object.fromEntries(assets.map(({ id }) => [id, { units, note: "" }]));

export function usePublicBalances(address: string, ledger: number, round: number): PublicBalances["byAsset"] {
  const [known, setKnown] = useState<PublicBalances>({ address: "", byAsset: {} });
  useEffect(() => {
    if (!address) return;
    let isCurrent = true;
    readAll(address).then(
      (byAsset) => isCurrent && setKnown({ address, byAsset }),
      () => isCurrent && setKnown({ address, byAsset: uniform("failed") }),
    );
    return () => {
      isCurrent = false;
    };
  }, [address, ledger, round]);
  return known.address === address ? known.byAsset : uniform("reading");
}
