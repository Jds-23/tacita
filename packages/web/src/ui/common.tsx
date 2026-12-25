import { type ReactNode, useState } from "react";
import { explorerLink } from "../config";
import { shorten } from "../disclosure";
import { CheckIcon, CopyIcon, LinkIcon } from "./icons";

const COPIED_MILLISECONDS = 1_800;

export function CopyButton({ text, children }: { text: string; children: ReactNode }) {
  const [outcome, setOutcome] = useState<"copied" | "failed">();
  const copy = async (): Promise<void> => {
    try {
      await navigator.clipboard.writeText(text);
      setOutcome("copied");
    } catch {
      setOutcome("failed");
    }
    setTimeout(() => setOutcome(undefined), COPIED_MILLISECONDS);
  };
  return (
    <button type="button" className="quiet" onClick={() => void copy()}>
      {outcome === "copied" ? <CheckIcon /> : <CopyIcon />}
      <span aria-live="polite">{outcome === "copied" ? "Copied" : outcome === "failed" ? "Copying was blocked" : children}</span>
    </button>
  );
}

export function ExplorerLink({ kind, id, children }: { kind: "tx" | "contract" | "account"; id: string; children?: ReactNode }) {
  const href = explorerLink(kind, id);
  const label = children ?? <code>{shorten(id)}</code>;
  if (!href) return <span title="Fixture data does not exist on the explorer">{label}</span>;
  return (
    <a href={href} target="_blank" rel="noreferrer noopener">
      {label}
      <LinkIcon />
      <span className="visually-hidden"> on the testnet explorer, opens a new tab</span>
    </a>
  );
}

export function Problem({ children }: { children: ReactNode }) {
  return (
    <p className="problem" role="alert">
      {children}
    </p>
  );
}

export function saveFile(name: string, text: string): void {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}
