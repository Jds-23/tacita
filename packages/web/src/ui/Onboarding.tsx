import { type FormEvent, useMemo, useState } from "react";
import { messageOf } from "../errors";
import { PRODUCT_SLUG } from "../product";
import type { Session } from "../session";
import { CopyButton, Problem, saveFile } from "./common";

const GROUP_LENGTH = 5;
const CHECKED_GROUPS = 3;
const MINIMUM_PASSPHRASE = 10;

type Step = "write" | "check" | "protect";

const groupsOf = (seed: string): string[] => seed.match(new RegExp(`.{1,${GROUP_LENGTH}}`, "g")) ?? [];

function pickGroups(count: number): number[] {
  const positions = Array.from({ length: count }, (_, position) => position);
  const picked: number[] = [];
  while (picked.length < CHECKED_GROUPS) {
    const [random = 0] = crypto.getRandomValues(new Uint32Array(1));
    picked.push(...positions.splice(random % positions.length, 1));
  }
  return picked.sort((left, right) => left - right);
}

function PassphraseForm({ action, onSubmit }: { action: string; onSubmit: (passphrase: string) => Promise<void> }) {
  const [passphrase, setPassphrase] = useState("");
  const [repeated, setRepeated] = useState("");
  const [problem, setProblem] = useState<string>();
  const [isBusy, setIsBusy] = useState(false);
  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    if (passphrase.length < MINIMUM_PASSPHRASE) return setProblem(`Use at least ${MINIMUM_PASSPHRASE} characters.`);
    if (passphrase !== repeated) return setProblem("The two passphrases differ.");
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
      <p>The passphrase encrypts the seed in this browser. It is not a backup: only the seed restores your money elsewhere.</p>
      <label>
        Passphrase
        <input type="password" autoComplete="new-password" value={passphrase} onChange={({ target }) => setPassphrase(target.value)} />
      </label>
      <label>
        Repeat passphrase
        <input type="password" autoComplete="new-password" value={repeated} onChange={({ target }) => setRepeated(target.value)} />
      </label>
      {problem && <Problem>{problem}</Problem>}
      <button type="submit" className="primary" disabled={isBusy}>
        {isBusy ? "Encrypting…" : action}
      </button>
    </form>
  );
}

function WriteSeed({ seed, onContinue }: { seed: string; onContinue: () => void }) {
  return (
    <div className="stack">
      <p>This seed is the only way to recover your money. Write it down. Anyone who has it can spend everything.</p>
      <ol className="seed" aria-label="Seed in groups">
        {groupsOf(seed).map((group, position) => (
          <li key={position}>
            <code>{group}</code>
          </li>
        ))}
      </ol>
      <div className="row">
        <CopyButton text={seed}>Copy seed</CopyButton>
        <button type="button" className="quiet" onClick={() => saveFile(`${PRODUCT_SLUG}-seed.txt`, `${seed}\n`)}>
          Save as file
        </button>
      </div>
      <button type="button" className="primary" onClick={onContinue}>
        I have a backup
      </button>
    </div>
  );
}

function CheckSeed({ seed, onContinue, onBack }: { seed: string; onContinue: () => void; onBack: () => void }) {
  const groups = groupsOf(seed);
  const asked = useMemo(() => pickGroups(groupsOf(seed).length), [seed]);
  const [answers, setAnswers] = useState<Record<number, string>>({});
  const [problem, setProblem] = useState<string>();
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    const isRight = asked.every((position) => answers[position]?.trim().toLowerCase() === groups[position]);
    if (isRight) onContinue();
    else setProblem("At least one group does not match your backup.");
  };
  return (
    <form onSubmit={submit} className="stack">
      <p>Type these groups from your backup.</p>
      <div className="row">
        {asked.map((position) => (
          <label key={position}>
            Group {position + 1}
            <input
              className="mono"
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              maxLength={GROUP_LENGTH}
              value={answers[position] ?? ""}
              onChange={({ target }) => setAnswers({ ...answers, [position]: target.value })}
            />
          </label>
        ))}
      </div>
      {problem && <Problem>{problem}</Problem>}
      <div className="row">
        <button type="submit" className="primary">
          Check backup
        </button>
        <button type="button" className="quiet" onClick={onBack}>
          Show the seed again
        </button>
      </div>
    </form>
  );
}

const TITLES: Record<Step, string> = { write: "Back up your seed", check: "Check your backup", protect: "Choose a passphrase" };

export function CreateWallet({ session, seed, onCancel }: { session: Session; seed: string; onCancel: () => void }) {
  const [step, setStep] = useState<Step>("write");
  return (
    <section className="sheet onboarding" aria-labelledby="create-title">
      <p className="progress-label">Step {Object.keys(TITLES).indexOf(step) + 1} of 3</p>
      <h1 id="create-title">{TITLES[step]}</h1>
      {step === "write" && <WriteSeed seed={seed} onContinue={() => setStep("check")} />}
      {step === "check" && <CheckSeed seed={seed} onContinue={() => setStep("protect")} onBack={() => setStep("write")} />}
      {step === "protect" && <PassphraseForm action="Create wallet" onSubmit={(passphrase) => session.create(seed, passphrase)} />}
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
        <label>
          Passphrase
          <input type="password" autoComplete="current-password" value={passphrase} onChange={({ target }) => setPassphrase(target.value)} />
        </label>
        {problem && <Problem>{problem}</Problem>}
        <button type="submit" className="primary" disabled={isBusy || passphrase.length === 0}>
          {isBusy ? "Opening…" : "Open"}
        </button>
      </form>
      {isErasing ? (
        <div className="problem">
          <p>This removes the encrypted seed from this browser. Without your backup the money is lost.</p>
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
          Forgot the passphrase?
        </button>
      )}
    </section>
  );
}
