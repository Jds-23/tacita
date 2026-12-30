import { type FormEvent, type ReactNode, useState } from "react";
import { messageOf } from "../errors";
import { Problem } from "../ui/common";
import { readable } from "./parts";

interface LinkFormProps {
  readonly problem: string | undefined;
  readonly isPairing: boolean;
  readonly onPair: (uri: string) => Promise<void>;
  readonly onStop: () => void;
  readonly children?: ReactNode;
}

export function LinkForm({ problem, isPairing, onPair, onStop, children }: LinkFormProps) {
  const [link, setLink] = useState("");
  const [failure, setFailure] = useState<string>();
  const uri = link.trim();
  const shownProblem = problem ?? failure;
  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    setFailure(undefined);
    try {
      await onPair(uri);
    } catch (error) {
      setFailure(messageOf(error));
    }
  };
  return (
    <form onSubmit={(event) => void submit(event)} className="stack">
      {children}
      <ol className="connect-howto">
        <li>In the app, choose WalletConnect.</li>
        <li>Copy the link it shows.</li>
        <li>Paste the link here.</li>
      </ol>
      <label>
        WalletConnect link
        <input
          className="mono"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="wc:"
          readOnly={isPairing}
          value={link}
          onChange={({ target }) => setLink(target.value)}
        />
      </label>
      {!isPairing && shownProblem !== undefined && <Problem>{readable(shownProblem)}</Problem>}
      {isPairing ? (
        <>
          <p role="status">Connecting to the app…</p>
          <button type="button" className="secondary" onClick={onStop}>
            Stop
          </button>
        </>
      ) : (
        <button type="submit" className="primary" disabled={uri.length === 0}>
          Continue
        </button>
      )}
    </form>
  );
}

export function RelayNotice() {
  return (
    <p className="hint">
      A WalletConnect relay passes the messages between the app and this page. They are encrypted, so the relay cannot read them. WalletConnect learns your IP address, your browser and when messages are sent, so it can link connections you make from one place.
    </p>
  );
}
