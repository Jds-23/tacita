import { type ChangeEvent, useId, useRef, useState } from "react";
import type { Disclosure } from "../../disclosure";
import { Problem } from "../common";
import { EyeIcon, SealIcon } from "../icons";
import { Tint } from "../Tint";
import type { Recipient } from "./recipient";

const MAXIMUM_FILE_BYTES = 65_536;
const UNREADABLE = "This file could not be read.";
const TOO_LARGE = "This file is too large to hold an address.";

function PrivateRecipient({ id }: { id: string }) {
  return (
    <>
      <p className="send-visibility">
        <SealIcon /> <strong>Private payment</strong>
      </p>
      <div className="identity">
        <div className="swatch">
          <Tint seed={id} />
        </div>
        <p>
          Address ID <code>{id}</code>
          <span className="hint">Compare this ID with the recipient over another channel.</span>
        </p>
      </div>
    </>
  );
}

function PublicRecipient({ disclosure }: { disclosure: Disclosure }) {
  return (
    <div className="send-public">
      <p className="send-visibility">
        <EyeIcon /> <strong>Public payment</strong>
      </p>
      <p>This is a public Stellar account. Everyone can see:</p>
      <ul>
        {disclosure.visible.map(({ label }) => (
          <li key={label}>{label}</li>
        ))}
      </ul>
    </div>
  );
}

interface RecipientFieldProps {
  readonly text: string;
  readonly recipient: Recipient;
  readonly disclosure: Disclosure;
  readonly onText: (text: string) => void;
}

export function RecipientField({ text, recipient, disclosure, onText }: RecipientFieldProps) {
  const [fileProblem, setFileProblem] = useState<string>();
  const edits = useRef(0);
  const help = useId();
  const change = (changed: string): void => {
    edits.current += 1;
    setFileProblem(undefined);
    onText(changed);
  };
  const readFile = async ({ target }: ChangeEvent<HTMLInputElement>): Promise<void> => {
    const [file] = target.files ?? [];
    target.value = "";
    if (!file) return;
    if (file.size > MAXIMUM_FILE_BYTES) return setFileProblem(TOO_LARGE);
    edits.current += 1;
    const edit = edits.current;
    try {
      const content = await file.text();
      if (edits.current === edit) change(content.trim());
    } catch {
      if (edits.current === edit) setFileProblem(UNREADABLE);
    }
  };
  const isRefused = recipient.kind === "own" || recipient.kind === "invalid";
  return (
    <div className="send-recipient">
      <label>
        To
        <textarea
          className="mono address-input"
          rows={3}
          spellCheck={false}
          autoComplete="off"
          autoCapitalize="off"
          aria-describedby={help}
          aria-invalid={isRefused}
          value={text}
          onChange={({ target }) => change(target.value)}
        />
      </label>
      <p className="hint" id={help}>
        Paste a private address for a private payment, or a Stellar address that starts with G or C for a public one.
      </p>
      <label className="file-button">
        Read it from a file
        <input type="file" accept="text/plain,.txt" onChange={(event) => void readFile(event)} />
      </label>
      {fileProblem && <Problem>{fileProblem}</Problem>}
      {isRefused && <Problem>{recipient.problem}</Problem>}
      <div className="send-kind" role="status">
        {recipient.kind === "private" && <PrivateRecipient id={recipient.id} />}
        {recipient.kind === "public" && <PublicRecipient disclosure={disclosure} />}
      </div>
    </div>
  );
}
