import { type FormEvent, type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { ErrorCode, type Outcome } from "../../../connect/src/protocol";
import { messageOf } from "../errors";
import { PRODUCT_NAME } from "../product";
import { Problem } from "../ui/common";
import { SealIcon } from "../ui/icons";
import type { Access, AccessState } from "./access";
import { Asker } from "./Asker";
import { Connect } from "./Connect";
import { Pairing } from "./Pairing";
import { type Place, Title, WalletLink, readable } from "./parts";
import { Sign } from "./Sign";
import { InvalidRequest } from "./signer";
import type { RemoteSource, RequestSource } from "./source";

const IDLE_TITLE = `Connect · ${PRODUCT_NAME}`;
const WAITING_TITLE = `Request waiting · ${PRODUCT_NAME}`;
const DECLINED: Outcome = { kind: "failed", error: { code: ErrorCode.declined, message: "The user declined the request." } };
const BROKEN: Outcome = { kind: "failed", error: { code: ErrorCode.internal, message: "The wallet could not complete the request." } };

interface Notice {
  readonly title: string;
  readonly text: string;
  readonly problem: string | undefined;
}

const NOTICES = {
  connected: { title: "Done", text: "The app now knows this account.", problem: undefined },
  signed: { title: "Done", text: "The app has the signature.", problem: undefined },
  declined: { title: "Declined", text: "The app was told that you declined.", problem: undefined },
  expired: { title: "The request is gone", text: "The app took it back or it ran out of time. Nothing was shared or signed.", problem: undefined },
  locked: { title: "The app is disconnected", text: "Locking the wallet ended the connection, because it lives only in this page.", problem: undefined },
  disconnected: { title: "The app is disconnected", text: "You ended the connection.", problem: undefined },
  stopped: { title: "Nothing is connected", text: "You stopped connecting to the app.", problem: undefined },
} as const satisfies Record<string, Notice>;
const PARTINGS: readonly (Notice | undefined)[] = [NOTICES.locked, NOTICES.disconnected, NOTICES.stopped];

function Frame({ children, actions }: { children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="connect">
      <header className="masthead">
        <span className="wordmark">
          <SealIcon /> {PRODUCT_NAME}
        </span>
        <span className="network">Testnet</span>
        <div className="masthead-actions">{actions}</div>
      </header>
      <main>{children}</main>
      <p className="hint connect-foot">Unaudited testnet prototype. Use test tokens only.</p>
    </div>
  );
}

export function NoOpener() {
  return (
    <Frame>
      <section className="sheet stack">
        <Title>Apps open this window</Title>
        <p>An app opens this window when it asks one of your disposable accounts to connect or to sign. There is nothing to do here without an app.</p>
        <WalletLink>Open the wallet</WalletLink>
      </section>
    </Frame>
  );
}

function Unlock({ access, place }: { access: Access; place: Place }) {
  const [passphrase, setPassphrase] = useState("");
  const [problem, setProblem] = useState<string>();
  const [isBusy, setIsBusy] = useState(false);
  const submit = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    setIsBusy(true);
    setProblem(undefined);
    try {
      await access.unlock(passphrase);
    } catch (error) {
      setProblem(messageOf(error));
      setIsBusy(false);
    }
  };
  return (
    <form onSubmit={(event) => void submit(event)} className="stack">
      <p>
        Check the address bar first. Your passphrase belongs only on <strong>{window.location.host}</strong>
        {place === "window" ? ", and the app that opened this window can replace it with another page." : "."}
      </p>
      <label>
        Passphrase
        <input type="password" autoComplete="current-password" autoFocus value={passphrase} onChange={({ target }) => setPassphrase(target.value)} />
      </label>
      {problem && <Problem>{problem}</Problem>}
      <button type="submit" className="primary" disabled={isBusy || passphrase.length === 0}>
        {isBusy ? "Opening…" : "Open"}
      </button>
    </form>
  );
}

function Missing({ title, children, onRetry }: { title: string; children: ReactNode; onRetry: () => Promise<void> }) {
  const [problem, setProblem] = useState<string>();
  const retry = async (): Promise<void> => {
    setProblem(undefined);
    try {
      await onRetry();
    } catch (error) {
      setProblem(messageOf(error));
    }
  };
  return (
    <>
      <Title>{title}</Title>
      <p>{children}</p>
      <WalletLink>Open the wallet</WalletLink>
      {problem && <Problem>{problem}</Problem>}
      <button type="button" className="primary" onClick={() => void retry()}>
        Try again
      </button>
    </>
  );
}

function Idle({ notice, place }: { notice: Notice | undefined; place: Place }) {
  return (
    <section className="sheet stack">
      <Title>{notice?.title ?? "Waiting for the app"}</Title>
      {notice && <p role="status">{notice.text}</p>}
      {notice?.problem !== undefined && <Problem>{readable(notice.problem)}</Problem>}
      <p>Keep this {place} open while you use the app. The next request appears here by itself.</p>
      {place === "tab" && <p className="hint">The connection lives only in this page. Locking the wallet or closing this tab ends it.</p>}
    </section>
  );
}

function Closed({ access, place, state }: { access: Access; place: Place; state: Exclude<AccessState, { phase: "open" }> }) {
  switch (state.phase) {
    case "loading":
      return <p role="status">Loading…</p>;
    case "failed":
      return (
        <Missing title="The wallet did not start" onRetry={() => access.retry()}>
          {state.message}
        </Missing>
      );
    case "absent":
      return (
        <Missing title="No wallet in this browser" onRetry={() => access.retry()}>
          Create or restore your wallet on its own page first, and make a disposable account there. Then come back to this {place}.
        </Missing>
      );
    case "locked":
      return (
        <>
          <h1>Open your wallet</h1>
          <Unlock access={access} place={place} />
        </>
      );
  }
}

interface PopupProps {
  readonly source: RequestSource;
  readonly remote?: RemoteSource;
  readonly access: Access;
}

export function Popup({ source, remote, access }: PopupProps) {
  const { asker, open } = useSyncExternalStore(source.subscribe, source.state);
  const phase = remote?.state().phase;
  const place: Place = remote ? "tab" : "window";
  const state = useSyncExternalStore(access.subscribe, access.state);
  const [notice, setNotice] = useState<Notice>();
  const [connected, setConnected] = useState<string>();
  const settled = useRef<string>(undefined);
  useEffect(() => {
    document.title = open ? WAITING_TITLE : IDLE_TITLE;
  }, [open]);

  useEffect(() => {
    let shown = source.state().open?.id;
    return source.subscribe(() => {
      const next = source.state().open?.id;
      if (shown !== undefined && next !== shown && settled.current !== shown) setNotice(NOTICES.expired);
      shown = next;
    });
  }, [source]);

  const part = (next: Notice): void => {
    if (!remote) return;
    settled.current = remote.state().open?.id;
    remote.close();
    setNotice(next);
  };
  const pair = async (uri: string): Promise<void> => {
    setNotice(undefined);
    setConnected(undefined);
    await remote?.pair(uri);
  };

  useEffect(() => {
    if (!remote) return;
    let wasOpen = access.state().phase === "open";
    return access.subscribe(() => {
      const isOpen = access.state().phase === "open";
      const { kind } = remote.state().phase;
      if (wasOpen && !isOpen && (kind === "pairing" || kind === "linked")) part(NOTICES.locked);
      wasOpen = isOpen;
    });
  }, [remote, access]);

  const finish = (id: string, outcome: Outcome, next: Notice): void => {
    if (source.state().open?.id !== id) return;
    setNotice(next);
    settled.current = id;
    source.answer(id, outcome);
  };
  const decline = (id: string): void => finish(id, DECLINED, NOTICES.declined);
  const fail = (id: string, error: unknown): void => {
    const problem = messageOf(error);
    if (error instanceof InvalidRequest) {
      const outcome: Outcome = { kind: "failed", error: { code: ErrorCode.invalid, message: problem } };
      return finish(id, outcome, { title: "Request refused", text: "This request is not valid, so nothing was signed.", problem });
    }
    finish(id, BROKEN, { title: "Request failed", text: "Nothing was signed. The app only learns that it failed.", problem });
  };

  useEffect(() => {
    if (!open || open.request.kind === "connect") return;
    access.check(open.request).catch((error: unknown) => {
      if (error instanceof InvalidRequest) fail(open.id, error);
    });
  }, [open, state.phase]);

  const connect = async (id: string, address: string): Promise<void> => {
    if (!(await access.confirm(address)) || source.state().open?.id !== id) return;
    setConnected(address);
    finish(id, { kind: "connected", address }, NOTICES.connected);
  };

  const isAskerShown = phase === undefined || phase.kind === "linked" || (phase.kind === "pairing" && open !== undefined);
  const page = (): ReactNode => {
    const hasEnded = phase?.kind === "ended";
    if (hasEnded || (!open && (phase?.kind === "idle" || (phase?.kind === "pairing" && !notice)))) {
      const parting = PARTINGS.includes(notice) ? notice : undefined;
      return (
        <Pairing
          title={parting?.title ?? (hasEnded ? NOTICES.disconnected.title : "Connect to an app")}
          status={parting?.text ?? (hasEnded ? phase.reason : notice?.text)}
          problem={phase.kind === "idle" ? (phase.problem ?? notice?.problem) : undefined}
          isPairing={phase.kind === "pairing"}
          onPair={pair}
          onStop={() => part(NOTICES.stopped)}
        />
      );
    }
    if (state.phase !== "open" || (open && state.accounts.length === 0)) {
      return (
        <section className="sheet stack">
          {state.phase === "open" ? (
            <Missing title="No disposable account yet" onRetry={() => access.reloadAccounts()}>
              Apps connect to a disposable account. Make one in the wallet, under Accounts, then come back to this {place}.
            </Missing>
          ) : (
            <Closed key={state.phase} access={access} place={place} state={state} />
          )}
          {open && (
            <button type="button" className="secondary" onClick={() => decline(open.id)}>
              Decline
            </button>
          )}
        </section>
      );
    }
    if (!open) return <Idle key={notice?.title} notice={notice} place={place} />;
    const { id, request } = open;
    if (!asker) throw new Error("a request has no asker");
    const { trust } = asker;
    if (request.kind === "connect") {
      return (
        <Connect
          key={id}
          trust={trust}
          accounts={state.accounts}
          onReload={() => access.reloadAccounts()}
          onConnect={(address) => void connect(id, address)}
          onDecline={() => decline(id)}
        />
      );
    }
    const { signer } = state;
    return (
      <Sign
        key={id}
        place={place}
        trust={trust}
        signer={signer}
        request={request}
        accounts={state.accounts}
        connected={connected}
        onSigned={(xdr) => finish(id, { kind: "signed", xdr, address: request.address }, NOTICES.signed)}
        onFailed={(error) => access.isCurrent(signer) && fail(id, error)}
        onDecline={() => decline(id)}
      />
    );
  };

  return (
    <Frame
      actions={
        <>
          {phase?.kind === "linked" && (
            <button type="button" className="quiet" onClick={() => part(NOTICES.disconnected)}>
              Disconnect
            </button>
          )}
          {state.phase === "open" && (
            <button type="button" className="quiet" onClick={() => access.lock()}>
              Lock
            </button>
          )}
        </>
      }
    >
      {asker && isAskerShown && <Asker asker={asker} open={open} />}
      {page()}
    </Frame>
  );
}
