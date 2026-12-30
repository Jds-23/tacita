import { useEffect, useState, useSyncExternalStore } from "react";
import { Connection } from "../connect/connection";
import { PRODUCT_NAME } from "../product";
import type { Session, State } from "../session";
import { Problem } from "./common";
import { Desk } from "./Desk";
import { SealIcon, ThemeIcon } from "./icons";
import { Landing } from "./Landing";
import { UnlockWallet } from "./Onboarding";
import { useRoute } from "./route";
import { Notices, toggleTheme } from "./Settings";
import { Shell } from "./Shell";

const ACTIVITY_EVENTS = ["pointerdown", "keydown"] as const;

function Masthead() {
  return (
    <header className="masthead">
      <span className="wordmark">
        <SealIcon /> {PRODUCT_NAME}
      </span>
      <span className="network">Testnet</span>
      <div className="masthead-actions">
        <button type="button" className="icon-button" onClick={toggleTheme} aria-label="Switch between light and dark">
          <ThemeIcon />
        </button>
      </div>
    </header>
  );
}

type ClosedState = Exclude<State, { readonly phase: "open" }>;

function Entrance({ session, state }: { session: Session; state: ClosedState }) {
  switch (state.phase) {
    case "loading":
      return <p role="status">Loading…</p>;
    case "failed":
      return <Problem>{state.message}</Problem>;
    case "absent":
      return <Landing session={session} />;
    case "locked":
      return <UnlockWallet session={session} />;
  }
}

export function App({ session }: { session: Session }) {
  const state = useSyncExternalStore(session.subscribe, session.state);
  const [connection] = useState(() => new Connection(session));
  const isWaiting = useSyncExternalStore(connection.subscribe, connection.state).remote.open !== undefined;
  const route = useRoute();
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
      {state.phase === "open" ? (
        <Shell session={session} snapshot={state.snapshot} sync={state.sync} page={route.page} isWaiting={isWaiting}>
          <Desk session={session} connection={connection} snapshot={state.snapshot} route={route} isCurrent={state.sync.kind !== "failed" && state.sync.kind !== "reconnecting"} />
        </Shell>
      ) : (
        <>
          <Masthead />
          <main>
            <Entrance session={session} state={state} />
          </main>
          <footer>
            <Notices />
          </footer>
        </>
      )}
    </>
  );
}
