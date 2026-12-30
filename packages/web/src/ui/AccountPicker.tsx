import { WALLET_FORMER_NAME, WALLET_NAME } from "../chain/account";
import { shorten } from "../disclosure";
import { ConnectVarial } from "./ConnectVarial";
import { ExplorerLink } from "./common";

const ADDRESS_LENGTH = 8;

interface PublicChoiceProps {
  readonly account: string;
  readonly builtIn: string;
  readonly onAccount: (address: string) => void;
}

export const publicName = (account: string, builtIn: string): string => (account === builtIn ? "In this wallet" : `From ${WALLET_NAME}`);

export function PublicChoice({ account, builtIn, onAccount }: PublicChoiceProps) {
  if (account === builtIn) return <ConnectVarial label={`Use a ${WALLET_NAME} account`} className="text-button" onConnected={onAccount} />;
  return (
    <button type="button" className="text-button" onClick={() => onAccount(builtIn)}>
      Use the account in this wallet
    </button>
  );
}

export function AccountPicker(props: PublicChoiceProps) {
  const { account, builtIn } = props;
  return (
    <div className="account">
      <span className="field-label">From public account</span>
      <div className="account-row">
        <ExplorerLink kind="account" id={account}>
          <code>{shorten(account, ADDRESS_LENGTH)}</code>
        </ExplorerLink>
        <span className="hint">{publicName(account, builtIn)}</span>
      </div>
      <PublicChoice {...props} />
      {account === builtIn && (
        <p className="hint">
          You can also pay from the {WALLET_NAME} extension, formerly {WALLET_FORMER_NAME}, set to Test Net.
        </p>
      )}
    </div>
  );
}
