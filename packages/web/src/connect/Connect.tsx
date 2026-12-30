import { useState } from "react";
import { messageOf } from "../errors";
import type { DisposableAccount } from "../wallet/protocol";
import { Problem } from "../ui/common";
import { AccountList } from "./AccountList";
import { ConnectFacts, Decision, Title, WalletLink } from "./parts";
import type { Trust } from "./source";

interface ConnectProps {
  readonly trust: Trust;
  readonly accounts: readonly DisposableAccount[];
  readonly onReload: () => Promise<void>;
  readonly onConnect: (address: string) => void;
  readonly onDecline: () => void;
}

export function Connect({ trust, accounts, onReload, onConnect, onDecline }: ConnectProps) {
  const [reloads, setReloads] = useState(0);
  const [chosen, setChosen] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const reload = async (): Promise<void> => {
    setProblem(undefined);
    try {
      await onReload();
      setReloads((count) => count + 1);
    } catch (error) {
      setProblem(messageOf(error));
    }
  };
  return (
    <section className="sheet stack" aria-label="Connect request">
      <Title>Connect an account</Title>
      <ConnectFacts />
      <AccountList accounts={accounts} chosen={chosen} reloads={reloads} onChoose={setChosen} />
      <div className="row">
        <WalletLink>Make a new account in the wallet</WalletLink>
        <button type="button" className="quiet" onClick={() => void reload()}>
          Check again
        </button>
      </div>
      {problem && <Problem>{problem}</Problem>}
      <Decision action="Connect" trust={trust} isBlocked={chosen === undefined} onAccept={() => chosen !== undefined && onConnect(chosen)} onDecline={onDecline} />
    </section>
  );
}
