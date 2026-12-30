import { useEffect, useState } from "react";
import { quoteSwap } from "../../chain/stellar";
import { nativeAsset } from "../../config";
import { RECONNECT_MILLISECONDS, isOutage, messageOf } from "../../errors";

export type Price =
  | { readonly kind: "reading" }
  | { readonly kind: "ready"; readonly output: bigint }
  | { readonly kind: "failed"; readonly message: string };

interface Quoted {
  readonly units: bigint;
  readonly price: Price;
}

const READING: Price = { kind: "reading" };

export function usePrice(asset: number, units: bigint, round: number): Price {
  const [quoted, setQuoted] = useState<Quoted>({ units: 0n, price: READING });
  useEffect(() => {
    if (units === 0n) return;
    let isCurrent = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = (): void => {
      quoteSwap(asset, nativeAsset.id, units).then(
        ({ output }) => isCurrent && setQuoted({ units, price: { kind: "ready", output } }),
        (error: unknown) => {
          if (!isCurrent) return;
          setQuoted({ units, price: { kind: "failed", message: messageOf(error) } });
          if (isOutage(error)) timer = setTimeout(ask, RECONNECT_MILLISECONDS);
        },
      );
    };
    ask();
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [asset, units, round]);
  if (units === 0n) return { kind: "ready", output: 0n };
  return quoted.units === units ? quoted.price : READING;
}
