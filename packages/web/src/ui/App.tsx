import { useEffect, useState, useSyncExternalStore } from "react";
import { contracts, hasFaucet, rpcHosts } from "../config";
import { RECONNECTING } from "../errors";
import { PRODUCT_NAME } from "../product";
import type { Session, State, SyncState } from "../session";
import { ExplorerLink, Problem } from "./common";
import { Desk } from "./Desk";
import { SealIcon, ThemeIcon } from "./icons";
import { Landing } from "./Landing";
import { UnlockWallet } from "./Onboarding";
import { SecretDialog } from "./SecretDialog";

const THEME_KEY = "theme";
const GLOAM_URL = "https://github.com/gloamlabs/gloam-stellar";
const ACTIVITY_EVENTS = ["pointerdown", "keydown"] as const;

function toggleTheme(): void {
  const theme = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = theme;
  localStorage.setItem(THEME_KEY, theme);
}

function syncText(sync: SyncState, ledger: number): string {
  if (sync.kind === "reconnecting") return RECONNECTING;
  if (sync.kind === "failed") return "Not up to date";
  if (ledger === 0) return "Reading the pool";
  const source = sync.kind === "current" && sync.source === "Stellar RPC" ? ", history from RPC" : "";
  return `Ledger ${ledger}${source}`;
}

function Masthead({ session, state, onShowSeed }: { session: Session; state: State; onShowSeed: () => void }) {
  return (
    <header className="masthead">
      <span className="wordmark">
        <SealIcon /> {PRODUCT_NAME}
      </span>
      <span className="network">Testnet</span>
      <div className="masthead-actions">
        {state.phase === "open" && (
          <>
            <span className="sync" data-state={state.sync.kind} role={state.sync.kind === "reconnecting" ? "status" : undefined}>
              {syncText(state.sync, state.snapshot.ledger)}
            </span>
            <button type="button" className="quiet" onClick={onShowSeed}>
              Seed
            </button>
            <button type="button" className="quiet" onClick={() => session.lock()}>
              Lock
            </button>
          </>
        )}
        <button type="button" className="icon-button" onClick={toggleTheme} aria-label="Switch between light and dark">
          <ThemeIcon />
        </button>
      </div>
    </header>
  );
}

function Page({ session, state }: { session: Session; state: State }) {
  switch (state.phase) {
    case "loading":
      return <p role="status">Loading…</p>;
    case "failed":
      return <Problem>{state.message}</Problem>;
    case "absent":
      return <Landing session={session} />;
    case "locked":
      return <UnlockWallet session={session} />;
    case "open":
      return (
        <>
          {state.sync.kind === "failed" && (
            <Problem>
              {state.sync.message} Balances below may be out of date.{" "}
              <button type="button" className="text-button" onClick={() => void session.sync().catch(() => undefined)}>
                Try again
              </button>
            </Problem>
          )}
          <Desk session={session} snapshot={state.snapshot} isCurrent={state.sync.kind !== "failed" && state.sync.kind !== "reconnecting"} />
        </>
      );
  }
}

const [firstHost, ...backupHosts] = rpcHosts;

function Footer() {
  return (
    <footer>
      <p>
        <strong>Unaudited testnet prototype.</strong> Use test tokens only. Swaps hide who traded, not the assets, amounts or time. Stellar account signatures and
        consensus are not post-quantum.
      </p>
      <p>
        <strong>Who sees you connect.</strong> This page reads Stellar through {firstHost}
        {backupHosts.length > 0 && `, or through ${backupHosts.join(" or ")} when it does not answer`}. The server in use sees your IP address, the amounts you ask
        prices for, the Stellar accounts you deposit from or withdraw to, all your disposable accounts, and your signed deposits. The relayer sees your IP address and the spends you send it.{hasFaucet && " The faucet sees your IP address and the one-time code of the note it pays."}
      </p>
      <p>
        <a href={GLOAM_URL} target="_blank" rel="noreferrer noopener">
          Gloam
        </a>{" "}
        built the earlier post-quantum pool on Stellar testnet. Trades run on Soroswap.
      </p>
      <p className="row">
        <ExplorerLink kind="contract" id={contracts.pool}>
          Pool contract
        </ExplorerLink>
        <ExplorerLink kind="contract" id={contracts.verifier}>
          Verifier contract
        </ExplorerLink>
      </p>
    </footer>
  );
}

export function App({ session }: { session: Session }) {
  const state = useSyncExternalStore(session.subscribe, session.state);
  const [isSeedOpen, setIsSeedOpen] = useState(false);
  useEffect(() => {
    const touch = (): void => session.touch();
    for (const name of ACTIVITY_EVENTS) window.addEventListener(name, touch, { passive: true });
    return () => {
      for (const name of ACTIVITY_EVENTS) window.removeEventListener(name, touch);
    };
  }, [session]);
  return (
    <>
      {__FIXTURE__ && (
        <p className="fixture-banner" role="note">
          Fixture mode. The pool, relayer, prices and transactions are local test data. Nothing here is on Stellar.
        </p>
      )}
      <Masthead session={session} state={state} onShowSeed={() => setIsSeedOpen(true)} />
      <main>
        <Page session={session} state={state} />
      </main>
      <Footer />
      {isSeedOpen && state.phase === "open" && (
        <SecretDialog
          title="Your seed"
          warning="Anyone who has this seed can spend everything."
          action="Show seed"
          reveal={(passphrase) => session.worker.call("revealSeed", passphrase)}
          onClose={() => setIsSeedOpen(false)}
        />
      )}
    </>
  );
}
