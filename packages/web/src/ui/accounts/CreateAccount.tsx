import { useRef, useState } from "react";
import { describe } from "../../amount";
import { nativeAsset } from "../../config";
import { messageOf } from "../../errors";
import type { Session } from "../../session";
import { Problem } from "../common";
import { Flow, FlowBar, Summary } from "../flow/Flow";
import { goTo, hrefOf } from "../route";
import { FIRST_FUNDING } from "./funding";
import { detailOf } from "./names";

const STEPS = ["Create the account", "Fund it from your sealed balance", "Use it, then shield back"];

export function CreateAccount({ session }: { session: Session }) {
  const [isCreating, setIsCreating] = useState(false);
  const [problem, setProblem] = useState<string>();
  const isBusy = useRef(false);
  const back = (): void => goTo("accounts");
  const create = async (): Promise<void> => {
    if (isBusy.current) return;
    isBusy.current = true;
    setIsCreating(true);
    setProblem(undefined);
    try {
      const next = await session.worker.call("addAccount");
      session.adopt(next);
      const added = next.accounts.at(-1);
      if (added) goTo("accounts", detailOf(added));
    } catch (error) {
      isBusy.current = false;
      setIsCreating(false);
      setProblem(messageOf(error));
    }
  };
  return (
    <Flow
      label="New disposable account"
      onBack={back}
      onSubmit={() => void create()}
      bar={<FlowBar action="Create account" missing={isCreating ? "Creating…" : undefined} onCancel={back} />}
      side={
        <>
          <Summary
            title="New account"
            status="Draft"
            steps={STEPS}
            rows={[
              { label: "Type", value: "Disposable Stellar account" },
              { label: "Network", value: "Stellar testnet" },
              { label: "Funded from", value: "Your sealed balance" },
              { label: "First funding", value: `At least ${describe(FIRST_FUNDING, nativeAsset.id)}` },
            ]}
            note="The account itself is public."
          />
          <a href={hrefOf("accounts")}>Open accounts</a>
        </>
      }
    >
      <h2>Create a disposable account</h2>
      <section className="sheet account-how" aria-labelledby="account-how-title">
        <h3 id="account-how-title">How it works</h3>
        <p>A normal Stellar account with no link to you on chain. Fund it from your sealed balance, use it anywhere on Stellar, then shield what is left.</p>
        <p>
          <strong>The account itself is public.</strong>
        </p>
        <p className="hint">Creating it writes nothing on chain. It appears there once you fund it.</p>
      </section>
      {problem && <Problem>{problem}</Problem>}
    </Flow>
  );
}
