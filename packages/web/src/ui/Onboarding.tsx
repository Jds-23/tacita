import { type FormEvent, useState } from "react";
import { messageOf } from "../errors";
import type { Session } from "../session";
import { Problem } from "./common";
import { PassphraseField } from "./PassphraseField";

function PassphraseForm({ action, onSubmit }: { action: string; onSubmit: (passphrase: string) => Promise<void> }) {
  const [passphrase, setPassphrase] = useState("");
  const [problem, setProblem] = useState<string>();
  const [isBusy, setIsBusy] = useState(false);
  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    setProblem(undefined);
    setIsBusy(true);
    try {
      await onSubmit(passphrase);
    } catch (error) {
      setProblem(messageOf(error));
      setIsBusy(false);
    }
  };
  return (
    <form onSubmit={(event) => void submit(event)} className="stack">
      <p>Any password works. It locks the wallet in this browser. Only your seed restores the wallet elsewhere, and you can see it in Settings.</p>
      <PassphraseField value={passphrase} onChange={setPassphrase} isNew />
      {problem && <Problem>{problem}</Problem>}
      <button type="submit" className="primary" disabled={isBusy || passphrase.length === 0}>
        {isBusy ? "Encrypting…" : action}
      </button>
    </form>
  );
}

export function CreateWallet({ session, seed, onCancel }: { session: Session; seed: string; onCancel: () => void }) {
  return (
    <section className="sheet onboarding" aria-labelledby="create-title">
      <h1 id="create-title">Choose a password</h1>
      <PassphraseForm action="Create wallet" onSubmit={(passphrase) => session.create(seed, passphrase)} />
      <button type="button" className="quiet" onClick={onCancel}>
        Cancel
      </button>
    </section>
  );
}

export function RestoreWallet({ session, onCancel }: { session: Session; onCancel: () => void }) {
  const [seed, setSeed] = useState("");
  return (
    <section className="sheet onboarding" aria-labelledby="restore-title">
      <h1 id="restore-title">Restore from a seed</h1>
      <label>
        Seed
        <textarea
          className="mono"
          rows={3}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="pqseed1…"
          value={seed}
          onChange={({ target }) => setSeed(target.value)}
        />
      </label>
      <PassphraseForm action="Restore wallet" onSubmit={(passphrase) => session.create(seed.replace(/\s/g, ""), passphrase)} />
      <button type="button" className="quiet" onClick={onCancel}>
        Cancel
      </button>
    </section>
  );
}

export function UnlockWallet({ session }: { session: Session }) {
  const [passphrase, setPassphrase] = useState("");
  const [problem, setProblem] = useState<string>();
  const [isBusy, setIsBusy] = useState(false);
  const [isErasing, setIsErasing] = useState(false);
  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    setIsBusy(true);
    setProblem(undefined);
    try {
      await session.unlock(passphrase);
    } catch (error) {
      setProblem(messageOf(error));
      setIsBusy(false);
    }
  };
  return (
    <section className="sheet onboarding" aria-labelledby="unlock-title">
      <h1 id="unlock-title">Open your wallet</h1>
      <form onSubmit={(event) => void submit(event)} className="stack">
        <PassphraseField value={passphrase} onChange={setPassphrase} />
        {problem && <Problem>{problem}</Problem>}
        <button type="submit" className="primary" disabled={isBusy || passphrase.length === 0}>
          {isBusy ? "Opening…" : "Open"}
        </button>
      </form>
      {isErasing ? (
        <div className="problem">
          <p>This removes the encrypted seed from this browser. Without your seed the money is lost.</p>
          <div className="row">
            <button type="button" className="danger" onClick={() => void session.erase()}>
              Remove wallet
            </button>
            <button type="button" className="quiet" onClick={() => setIsErasing(false)}>
              Keep it
            </button>
          </div>
        </div>
      ) : (
        <button type="button" className="quiet" onClick={() => setIsErasing(true)}>
          Forgot the password?
        </button>
      )}
    </section>
  );
}
