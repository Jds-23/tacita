import { type ReactNode, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import "../styles/connect.css";
import type { Trust } from "./source";

const GUARD_MILLISECONDS = 700;
const MAXIMUM_COVERED_SHARE = 0.5;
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

function useGuard(isRead: boolean): Guard {
  const [isReady, setIsReady] = useState(false);
  const shownAt = useRef(performance.now());
  useLayoutEffect(() => {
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
  }, [isRead]);
  return { isReady, allows: () => performance.now() - shownAt.current >= GUARD_MILLISECONDS };
}

function useSeen(end: RefObject<HTMLElement | null>, cover: RefObject<HTMLElement | null>): boolean {
  const [isSeen, setIsSeen] = useState(false);
  useEffect(() => {
    const [marker, bar] = [end.current, cover.current];
    if (isSeen || !marker || !bar) return;
    let watching: IntersectionObserver | undefined;
    const watch = (): void => {
      watching?.disconnect();
      const covered = Math.min(bar.offsetHeight, window.innerHeight * MAXIMUM_COVERED_SHARE);
      watching = new IntersectionObserver((entries) => entries.some(({ isIntersecting }) => isIntersecting) && setIsSeen(true), {
        rootMargin: `0px 0px -${Math.floor(covered)}px 0px`,
      });
      watching.observe(marker);
    };
    const resizing = new ResizeObserver(watch);
    resizing.observe(bar);
    window.addEventListener("resize", watch);
    return () => {
      watching?.disconnect();
      resizing.disconnect();
      window.removeEventListener("resize", watch);
    };
  }, [isSeen]);
  return isSeen;
}

interface DecisionProps {
  readonly action: string;
  readonly trust: Trust;
  readonly isBlocked: boolean;
  readonly mustReadAll?: boolean;
  readonly onAccept: () => void;
  readonly onDecline: () => void;
  readonly children?: ReactNode;
}

export function Decision({ action, trust, isBlocked, mustReadAll = false, onAccept, onDecline, children }: DecisionProps) {
  const end = useRef<HTMLParagraphElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const isSeen = useSeen(end, bar);
  const isRead = isSeen || !mustReadAll;
  const { isReady, allows } = useGuard(isRead);
  const [isTrustedAnyway, setIsTrustedAnyway] = useState(false);
  const isRefused = trust === "scam" || (trust === "mismatch" && !isTrustedAnyway);
  const isUnavailable = isBlocked || isRefused;
  const goToEnd = (): void => {
    end.current?.scrollIntoView({ block: "center" });
    end.current?.focus({ preventScroll: true });
  };
  return (
    <>
      {mustReadAll && (
        <p ref={end} tabIndex={-1} className="hint connect-end">
          End of the request
        </p>
      )}
      <div ref={bar} className="connect-bar">
        {children}
        {trust === "mismatch" && (
          <label className="connect-override">
            <input type="checkbox" checked={isTrustedAnyway} onChange={({ target }) => setIsTrustedAnyway(target.checked)} />
            I trust this app anyway
          </label>
        )}
        {!isRead && (
          <button type="button" className="quiet connect-skip" onClick={goToEnd}>
            Go to the end of the request
          </button>
        )}
        <div className="connect-decision">
          <button type="button" className="secondary" onClick={onDecline}>
            Decline
          </button>
          <button type="button" className="primary" disabled={!isRead || !isReady || isUnavailable} onClick={() => allows() && onAccept()}>
            {isRead || isUnavailable ? action : "Scroll to the end"}
          </button>
        </div>
      </div>
    </>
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
