import { useEffect, useState } from "react";
import { quoteSwap } from "../../chain/stellar";
import { assetById, nativeAsset } from "../../config";
import { RECONNECT_MILLISECONDS, isOutage, messageOf } from "../../errors";

export type Price =
  | { readonly kind: "reading" }
  | { readonly kind: "ready"; readonly output: bigint }
  | { readonly kind: "failed"; readonly message: string };

const READING: Price = { kind: "reading" };

export const oneOf = (asset: number): bigint => 10n ** BigInt(assetById(asset).decimals);

export function usePrice(asset: number, isNeeded: boolean, round: number): Price {
  const [price, setPrice] = useState<Price>(READING);
  useEffect(() => {
    if (!isNeeded) return;
    let isCurrent = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = (): void => {
      quoteSwap(asset, nativeAsset.id, oneOf(asset)).then(
        ({ output }) => isCurrent && setPrice({ kind: "ready", output }),
        (error: unknown) => {
          if (!isCurrent) return;
          setPrice({ kind: "failed", message: messageOf(error) });
          if (isOutage(error)) timer = setTimeout(ask, RECONNECT_MILLISECONDS);
        },
      );
    };
    setPrice(READING);
    ask();
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [asset, isNeeded, round]);
  return price;
}
