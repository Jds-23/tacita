import { type FormEvent, useState } from "react";
import { messageOf } from "../errors";
import type { Session } from "../session";
import { CopyButton, Problem } from "./common";
import { Dialog } from "./Dialog";

export function SeedDialog({ session, onClose }: { session: Session; onClose: () => void }) {
  const [passphrase, setPassphrase] = useState("");
  const [seed, setSeed] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const reveal = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    setProblem(undefined);
    try {
      setSeed(await session.worker.call("revealSeed", passphrase));
    } catch (error) {
      setProblem(messageOf(error));
    }
  };
  return (
    <Dialog title="Your seed" onClose={onClose}>
      {seed ? (
        <div className="stack">
          <p>Anyone who has this seed can spend everything.</p>
          <code className="seed-text">{seed}</code>
          <CopyButton text={seed}>Copy seed</CopyButton>
        </div>
      ) : (
        <form onSubmit={(event) => void reveal(event)} className="stack">
          <label>
            Passphrase
            <input type="password" autoComplete="current-password" value={passphrase} onChange={({ target }) => setPassphrase(target.value)} />
          </label>
          {problem && <Problem>{problem}</Problem>}
          <button type="submit" className="primary" disabled={!passphrase}>
            Show seed
          </button>
        </form>
      )}
    </Dialog>
  );
}
