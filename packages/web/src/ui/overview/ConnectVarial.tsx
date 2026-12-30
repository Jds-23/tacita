import { useState } from "react";
import { WALLET_NAME, WALLET_URL, WalletMissing, connectAccount } from "../../chain/account";
import { messageOf } from "../../errors";
import { Problem } from "../common";

export function ConnectVarial({ label, className, onConnected }: { label: string; className: string; onConnected: (address: string) => void }) {
  const [problem, setProblem] = useState<unknown>();
  const [isBusy, setIsBusy] = useState(false);
  const connect = async (): Promise<void> => {
    setIsBusy(true);
    setProblem(undefined);
    try {
      onConnected(await connectAccount());
    } catch (error) {
      setProblem(error);
    } finally {
      setIsBusy(false);
    }
  };
  return (
    <>
      <button type="button" className={className} disabled={isBusy} onClick={() => void connect()}>
        {isBusy ? `Waiting for ${WALLET_NAME}…` : label}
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
    </>
  );
}
