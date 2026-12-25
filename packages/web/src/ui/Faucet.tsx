import { useEffect, useState } from "react";
import { describe, formatUnits } from "../amount";
import { type FaucetStatus, fetchFaucet } from "../chain/faucet";
import { assetById } from "../config";
import { shorten } from "../disclosure";
import { RECONNECT_MILLISECONDS, Unreachable, isUnavailable, messageOf } from "../errors";
import { type Intent, offeredIntent, requestedIntent } from "../operation";
import type { FaucetRequest } from "../wallet/protocol";
import { ExplorerLink, Problem } from "./common";

type Stage = { readonly kind: "loading" } | { readonly kind: "ready"; readonly status: FaucetStatus } | { readonly kind: "failed"; readonly error: unknown };

interface FaucetProps {
  readonly isFirst?: boolean;
  readonly request: FaucetRequest | undefined;
  readonly onStart: (intent: Intent) => void;
}

const problemText = (error: unknown): string => (error instanceof Unreachable ? "The faucet is not running or cannot be reached." : messageOf(error));

function Offer({ isFirst, onStart }: Omit<FaucetProps, "request">) {
  const [stage, setStage] = useState<Stage>({ kind: "loading" });
  const ask = (): void => {
    fetchFaucet().then(
      (status) => setStage({ kind: "ready", status }),
      (error: unknown) => setStage({ kind: "failed", error }),
    );
  };
  const load = (): void => {
    setStage({ kind: "loading" });
    ask();
  };
  useEffect(load, []);
  useEffect(() => {
    if (stage.kind !== "failed" || !isUnavailable(stage.error)) return;
    const timer = setTimeout(ask, RECONNECT_MILLISECONDS);
    return () => clearTimeout(timer);
  }, [stage]);
  if (stage.kind === "loading") {
    return (
      <p className="hint" role="status">
        Asking the faucet what it can give…
      </p>
    );
  }
  if (stage.kind === "failed") {
    return (
      <Problem>
        {problemText(stage.error)} You can still deposit from a Stellar account.{" "}
        <button type="button" className="text-button" onClick={load}>
          Try again
        </button>
      </Problem>
    );
  }
  const { status } = stage;
  const asset = assetById(status.asset);
  return (
    <>
      <button type="button" className={isFirst ? "primary" : "secondary"} onClick={() => onStart(offeredIntent(status))}>
        Get {formatUnits(status.amount, asset)} test {asset.code}
      </button>
      <p>The faucet pays straight into your sealed balance. You need no extension and no Stellar account.</p>
      <p className="hint">
        Public: the faucet's account{" "}
        <ExplorerLink kind="account" id={status.account}>
          <code>{shorten(status.account)}</code>
        </ExplorerLink>
        , {describe(status.amount, status.asset)}, the time and a one-time code of your note. Not on chain: your private address and what you do next.
      </p>
    </>
  );
}

function Requested({ request, onStart }: { request: FaucetRequest; onStart: FaucetProps["onStart"] }) {
  return (
    <>
      <p role="status">You asked for {describe(request.units, request.asset)}. The deposit is not in the pool yet and appears here when it arrives.</p>
      <button type="button" className="secondary" onClick={() => onStart(requestedIntent(request))}>
        Ask again
      </button>
      <p className="hint">This asks for the same deposit, which is paid only once.</p>
    </>
  );
}

export function Faucet({ isFirst = false, request, onStart }: FaucetProps) {
  return (
    <section className={isFirst ? "faucet sheet" : "faucet"} aria-label="Test funds">
      {isFirst && <h2>Start with free test funds</h2>}
      {request ? <Requested request={request} onStart={onStart} /> : <Offer isFirst={isFirst} onStart={onStart} />}
    </section>
  );
}
