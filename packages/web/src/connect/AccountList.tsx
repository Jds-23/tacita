import { useState } from "react";
import { balanceText, useAccountStates } from "../ui/accountStates";
import type { DisposableAccount } from "../wallet/protocol";

const NO_ACCOUNTS: readonly DisposableAccount[] = [];

interface AccountListProps {
  readonly accounts: readonly DisposableAccount[];
  readonly chosen: string | undefined;
  readonly reloads: number;
  readonly used?: ReadonlyMap<string, string>;
  readonly onChoose: (address: string) => void;
}

export function AccountList({ accounts, chosen, reloads, used, onChoose }: AccountListProps) {
  const [areBalancesShown, setAreBalancesShown] = useState(false);
  const states = useAccountStates(areBalancesShown ? accounts : NO_ACCOUNTS, reloads);
  return (
    <>
      <fieldset className="connect-accounts">
        <legend>Choose the account for this app</legend>
        {[...accounts].reverse().map(({ index, address }) => (
          <label key={address} data-account={address}>
            <input type="radio" name="account" value={address} checked={chosen === address} onChange={() => onChoose(address)} />
            <strong>Account {index + 1}</strong>
            {used?.has(address) && <span className="connect-used">Used in this session with {used.get(address)}</span>}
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
    </>
  );
}
