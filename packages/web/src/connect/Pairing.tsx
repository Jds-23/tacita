import { type FormEvent, useState } from "react";
import { messageOf } from "../errors";
import { Problem } from "../ui/common";
import { Title, readable } from "./parts";

interface PairingProps {
  readonly title: string;
  readonly status: string | undefined;
  readonly problem: string | undefined;
  readonly isPairing: boolean;
  readonly onPair: (uri: string) => Promise<void>;
  readonly onStop: () => void;
}

export function Pairing({ title, status, problem, isPairing, onPair, onStop }: PairingProps) {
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
    <section className="sheet stack">
      <Title>{title}</Title>
      {status !== undefined && <p role="status">{readable(status)}</p>}
      <form onSubmit={(event) => void submit(event)} className="stack">
        <p>{status === undefined ? "Use a disposable account in another Stellar app." : "To connect another app:"}</p>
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
      <p className="hint">
        A WalletConnect relay passes the messages between the app and this page. They are encrypted, so the relay cannot read them. WalletConnect learns your IP address, your browser and when messages are sent, so it can link connections you make from one place.
      </p>
      <p className="hint">The connection lives only in this page. Locking the wallet or closing this tab ends it.</p>
    </section>
  );
}
