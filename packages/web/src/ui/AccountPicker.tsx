import { WALLET_FORMER_NAME, WALLET_NAME } from "../chain/account";
import { shorten } from "../disclosure";
import { ConnectVarial } from "./ConnectVarial";
import { ExplorerLink } from "./common";

const ADDRESS_LENGTH = 8;

export function AccountPicker({ account, onAccount }: { account: string; onAccount: (address: string) => void }) {
  return (
    <div className="account">
      <span className="field-label">From Stellar account</span>
      {account ? (
        <div className="account-row">
          <ExplorerLink kind="account" id={account}>
            <code>{shorten(account, ADDRESS_LENGTH)}</code>
          </ExplorerLink>
          <ConnectVarial label="Use another" className="text-button" onConnected={onAccount} />
        </div>
      ) : (
        <>
          <ConnectVarial label={`Connect ${WALLET_NAME}`} className="secondary" onConnected={onAccount} />
          <WalletHint />
        </>
      )}
    </div>
  );
}

export function WalletHint() {
  return (
    <p className="hint">
      Works with the {WALLET_NAME} extension, formerly {WALLET_FORMER_NAME}, set to Test Net.
    </p>
  );
}
