import { LinkForm, RelayNotice } from "./LinkForm";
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
  return (
    <section className="sheet stack">
      <Title>{title}</Title>
      {status !== undefined && <p role="status">{readable(status)}</p>}
      <LinkForm problem={problem} isPairing={isPairing} onPair={onPair} onStop={onStop}>
        <p>{status === undefined ? "Use a disposable account in another Stellar app." : "To connect another app:"}</p>
      </LinkForm>
      <RelayNotice />
      <p className="hint">The connection lives only in this page. Locking the wallet or closing this tab ends it.</p>
    </section>
  );
}
