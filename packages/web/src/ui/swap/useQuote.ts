import { useEffect, useState } from "react";
import { type PriceQuote, quoteSwap } from "../../chain/stellar";
import { RECONNECT_MILLISECONDS, isOutage, messageOf } from "../../errors";

const QUOTE_DELAY_MILLISECONDS = 500;

export type QuoteState =
  | { readonly kind: "none" }
  | { readonly kind: "loading" }
  | { readonly kind: "reconnecting" }
  | { readonly kind: "ready"; readonly quote: PriceQuote }
  | { readonly kind: "failed"; readonly message: string };

export function useQuote(sold: number, bought: number, units: bigint): { readonly state: QuoteState; readonly refresh: () => void } {
  const [state, setState] = useState<QuoteState>({ kind: "none" });
  const [round, setRound] = useState(0);
  useEffect(() => {
    if (units === 0n) {
      setState({ kind: "none" });
      return;
    }
    let isWanted = true;
    setState({ kind: "loading" });
    const ask = (): void => {
      quoteSwap(sold, bought, units).then(
        (quote) => isWanted && setState({ kind: "ready", quote }),
        (error: unknown) => {
          if (!isWanted) return;
          if (!isOutage(error)) return setState({ kind: "failed", message: messageOf(error) });
          setState({ kind: "reconnecting" });
          timer = setTimeout(ask, RECONNECT_MILLISECONDS);
        },
      );
    };
    let timer = setTimeout(ask, QUOTE_DELAY_MILLISECONDS);
    return () => {
      isWanted = false;
      clearTimeout(timer);
    };
  }, [sold, bought, units, round]);
  return { state, refresh: () => setRound((count) => count + 1) };
}
