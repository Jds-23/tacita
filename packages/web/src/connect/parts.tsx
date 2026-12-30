import { type ReactNode, useEffect, useRef, useState } from "react";
import "../styles/connect.css";
import type { Trust } from "./source";

const GUARD_MILLISECONDS = 700;
const WALLET_PAGE = "./";
const UNSEEN_CHARACTERS = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu;

export const readable = (text: string): string => text.replace(UNSEEN_CHARACTERS, (character) => `\\u{${character.codePointAt(0)?.toString(16)}}`);

export type Place = "window" | "tab";

export type Level = 1 | 2;

export function Title({ level = 1, children }: { level?: Level; children: ReactNode }) {
  const Heading = level === 1 ? "h1" : "h2";
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus(), []);
  return (
    <Heading ref={heading} tabIndex={-1} className="connect-title">
      {children}
    </Heading>
  );
}

export function WalletLink({ children }: { children: ReactNode }) {
  return (
    <a className="connect-wallet-link" href={WALLET_PAGE} target="_blank" rel="noreferrer noopener">
      {children}
      <span className="visually-hidden">, opens a new tab</span>
    </a>
  );
}

interface Guard {
  readonly isReady: boolean;
  readonly allows: () => boolean;
}

function useGuard(): Guard {
  const [isReady, setIsReady] = useState(false);
  const shownAt = useRef(performance.now());
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const restart = (): void => {
      shownAt.current = performance.now();
      setIsReady(false);
      clearTimeout(timer);
      timer = setTimeout(() => setIsReady(true), GUARD_MILLISECONDS);
    };
    const restartEarlyClick = (): void => {
      if (performance.now() - shownAt.current < GUARD_MILLISECONDS) restart();
    };
    restart();
    window.addEventListener("pointerdown", restartEarlyClick);
    window.addEventListener("focus", restart);
    document.addEventListener("visibilitychange", restart);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("pointerdown", restartEarlyClick);
      window.removeEventListener("focus", restart);
      document.removeEventListener("visibilitychange", restart);
    };
  }, []);
  return { isReady, allows: () => performance.now() - shownAt.current >= GUARD_MILLISECONDS };
}

interface DecisionProps {
  readonly action: string;
  readonly trust: Trust;
  readonly isBlocked: boolean;
  readonly onAccept: () => void;
  readonly onDecline: () => void;
  readonly children?: ReactNode;
}

export function Decision({ action, trust, isBlocked, onAccept, onDecline, children }: DecisionProps) {
  const { isReady, allows } = useGuard();
  const [isTrustedAnyway, setIsTrustedAnyway] = useState(false);
  const isRefused = trust === "scam" || (trust === "mismatch" && !isTrustedAnyway);
  return (
    <div className="connect-bar">
      {children}
      {trust === "mismatch" && (
        <label className="connect-override">
          <input type="checkbox" checked={isTrustedAnyway} onChange={({ target }) => setIsTrustedAnyway(target.checked)} />
          I trust this app anyway
        </label>
      )}
      <div className="connect-decision">
        <button type="button" className="secondary" onClick={onDecline}>
          Decline
        </button>
        <button type="button" className="primary" disabled={!isReady || isBlocked || isRefused} onClick={() => allows() && onAccept()}>
          {action}
        </button>
      </div>
    </div>
  );
}

export function ConnectFacts() {
  return (
    <ul className="connect-facts">
      <li>The app learns the address you choose. It can see its public balance and history.</li>
      <li>Using one account in two apps links them. Use one account per app.</li>
      <li>Connecting does not allow the app to sign anything alone. You decide on each request here.</li>
    </ul>
  );
}
