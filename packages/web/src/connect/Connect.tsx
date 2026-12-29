import { useState } from "react";
import { messageOf } from "../errors";
import type { DisposableAccount } from "../wallet/protocol";
import { balanceText, useAccountStates } from "../ui/accountStates";
import { Problem } from "../ui/common";
import { Decision, Title, WalletLink } from "./parts";
import type { Trust } from "./source";

const NO_ACCOUNTS: readonly DisposableAccount[] = [];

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
  const [areBalancesShown, setAreBalancesShown] = useState(false);
  const states = useAccountStates(areBalancesShown ? accounts : NO_ACCOUNTS, reloads);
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
      <ul className="connect-facts">
        <li>The app learns the address you choose. It can see its public balance and history.</li>
        <li>Using one account in two apps links them. Use one account per app.</li>
        <li>Connecting does not allow the app to sign anything alone. You decide on each request here.</li>
      </ul>
      <fieldset className="connect-accounts">
        <legend>Choose the account for this app</legend>
        {[...accounts].reverse().map(({ index, address }) => (
          <label key={address} data-account={address}>
            <input type="radio" name="account" value={address} checked={chosen === address} onChange={() => setChosen(address)} />
            <strong>Account {index + 1}</strong>
            {areBalancesShown && <span className="account-balance">{balanceText(states[address])}</span>}
            <code>{address}</code>
          </label>
        ))}
      </fieldset>
      {!areBalancesShown && (
        <div className="stack">
          <button type="button" className="secondary" onClick={() => setAreBalancesShown(true)}>
            Show balances
          </button>
          <p className="hint">This asks a Stellar server about all these accounts at once, so that server can link them.</p>
        </div>
      )}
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
