import { useState } from "react";
import { WALLET_FORMER_NAME, WALLET_NAME, WALLET_URL, WalletMissing, connectAccount } from "../../chain/account";
import { messageOf } from "../../errors";
import { Problem } from "../common";

export function ConnectPublic({ account, onPublicAccount }: { account: string; onPublicAccount: (address: string) => void }) {
  const [problem, setProblem] = useState<unknown>();
  const [isBusy, setIsBusy] = useState(false);
  const connect = async (): Promise<void> => {
    setIsBusy(true);
    setProblem(undefined);
    try {
      onPublicAccount(await connectAccount());
    } catch (error) {
      setProblem(error);
    } finally {
      setIsBusy(false);
    }
  };
  return (
    <div className="receive-connect">
      <button type="button" className={account ? "text-button" : "primary"} disabled={isBusy} onClick={() => void connect()}>
        {isBusy ? `Waiting for ${WALLET_NAME}…` : account ? "Use another account" : `Connect ${WALLET_NAME}`}
      </button>
      {problem !== undefined && (
        <Problem>
          {messageOf(problem)}{" "}
          {problem instanceof WalletMissing && (
            <a href={WALLET_URL} target="_blank" rel="noreferrer noopener">
              Get the extension
            </a>
          )}
        </Problem>
      )}
      {!account && (
        <p className="hint">
          Works with the {WALLET_NAME} extension, formerly {WALLET_FORMER_NAME}, set to Test Net.
        </p>
      )}
    </div>
  );
}
