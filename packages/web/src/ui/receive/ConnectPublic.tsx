import { WALLET_NAME } from "../../chain/account";
import { WalletHint } from "../AccountPicker";
import { ConnectVarial } from "../ConnectVarial";

export function ConnectPublic({ account, onPublicAccount }: { account: string; onPublicAccount: (address: string) => void }) {
  return (
    <div className="receive-connect">
      <ConnectVarial label={account ? "Use another account" : `Connect ${WALLET_NAME}`} className={account ? "text-button" : "primary"} onConnected={onPublicAccount} />
      {!account && <WalletHint />}
    </div>
  );
}
