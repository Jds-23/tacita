import { type FormEvent, useState } from "react";
import { messageOf } from "../errors";
import { CopyButton, Problem } from "./common";
import { Dialog } from "./Dialog";

interface SecretDialogProps {
  readonly title: string;
  readonly warning: string;
  readonly action: string;
  readonly reveal: (passphrase: string) => Promise<string>;
  readonly onClose: () => void;
}

export function SecretDialog({ title, warning, action, reveal, onClose }: SecretDialogProps) {
  const [passphrase, setPassphrase] = useState("");
  const [secret, setSecret] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    setProblem(undefined);
    try {
      setSecret(await reveal(passphrase));
    } catch (error) {
      setProblem(messageOf(error));
    }
  };
  return (
    <Dialog title={title} onClose={onClose}>
      {secret ? (
        <div className="stack">
          <p>{warning}</p>
          <code className="seed-text">{secret}</code>
          <CopyButton text={secret}>Copy</CopyButton>
        </div>
      ) : (
        <form onSubmit={(event) => void submit(event)} className="stack">
          <label>
            Passphrase
            <input type="password" autoComplete="current-password" value={passphrase} onChange={({ target }) => setPassphrase(target.value)} />
          </label>
          {problem && <Problem>{problem}</Problem>}
          <button type="submit" className="primary" disabled={!passphrase}>
            {action}
          </button>
        </form>
      )}
    </Dialog>
  );
}
