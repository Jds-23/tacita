import { useState, useSyncExternalStore } from "react";
import { describe, parseAmount } from "../../amount";
import { hasWalletConnect, nativeAsset } from "../../config";
import { AccountList } from "../../connect/AccountList";
import { Asker } from "../../connect/Asker";
import type { Connection, ConnectionState, Parted } from "../../connect/connection";
import { LinkForm, RelayNotice } from "../../connect/LinkForm";
import { ConnectFacts, Decision, Title, readable } from "../../connect/parts";
import { Sign } from "../../connect/Sign";
import type { OpenRequest, Trust } from "../../connect/source";
import { shorten } from "../../disclosure";
import { messageOf } from "../../errors";
import type { Intent } from "../../operation";
import type { DisposableAccount, Snapshot } from "../../wallet/protocol";
import { spendable, useAccountStates } from "../accountStates";
import { FIRST_FUNDING } from "../accounts/funding";
import { ExplorerLink, Problem } from "../common";
import { AmountCard, amountProblem } from "../flow/AmountCard";
import { Tile } from "../flow/Choices";
import { hrefOf } from "../route";
import { type PageProps, availableOf, pendingOf } from "./page";
import "../../styles/flow.css";

const PANEL_LEVEL = 2;
const NO_ACCOUNTS: readonly DisposableAccount[] = [];

const nameOf = ({ accounts }: Snapshot, address: string): string => {
  const known = accounts.find((account) => account.address === address);
  return known ? `Account ${known.index + 1}` : "Your account";
};

const isFunded = ({ events }: Snapshot, address: string): boolean => events.some((event) => event.operation === "withdraw" && event.recipient === address);

interface ChoiceProps {
  readonly connection: Connection;
  readonly state: ConnectionState;
  readonly snapshot: Snapshot;
  readonly id: string;
  readonly trust: Trust;
  readonly onReview: (intent: Intent) => void;
}

function NewAccount({ connection, state: { created }, snapshot, id, trust, onReview }: ChoiceProps) {
  const [amount, setAmount] = useState("");
  const [problem, setProblem] = useState<string>();
  const [isBusy, setIsBusy] = useState(false);
  const available = availableOf(snapshot, nativeAsset.id);
  const isWaiting = created !== undefined && pendingOf(snapshot, nativeAsset.id) > 0n;
  const attempt = async (action: () => Promise<void>): Promise<void> => {
    setProblem(undefined);
    setIsBusy(true);
    try {
      await action();
    } catch (error) {
      setProblem(messageOf(error));
    } finally {
      setIsBusy(false);
    }
  };
  const decline = (): void => connection.decline(id);
  if (created !== undefined && isFunded(snapshot, created)) {
    return (
      <>
        <p role="status">
          <strong>{nameOf(snapshot, created)} is funded.</strong> Connect it to finish.
        </p>
        <code>{created}</code>
        {problem && <Problem>{problem}</Problem>}
        <Decision key="connect" action="Connect" trust={trust} isBlocked={isBusy} onAccept={() => void attempt(() => connection.connect(id, created))} onDecline={decline} />
      </>
    );
  }
  const missing = amountProblem(amount, nativeAsset.id, available, "Your sealed balance does not cover this amount.");
  const isTooSmall = missing === undefined && parseAmount(amount, nativeAsset) < FIRST_FUNDING;
  const hint = isTooSmall ? `Use at least ${describe(FIRST_FUNDING, nativeAsset.id)}, so the account can keep its reserve and pay network fees.` : amount ? missing : undefined;
  const fund = async (): Promise<void> => {
    const units = parseAmount(amount, nativeAsset);
    const recipient = created ?? (await connection.createAccount());
    onReview({ kind: "fund", asset: nativeAsset.id, units, recipient });
  };
  return (
    <>
      {created !== undefined && <p role="status">{nameOf(snapshot, created)} is made. {isWaiting ? "Its funding is on the way. This continues by itself." : "It has no funds yet."}</p>}
      {!isWaiting && (
        <>
          <AmountCard label="How much do you want to use in this app?" asset={nativeAsset.id} amount={amount} available={available} balanceLabel="sealed" onAmount={setAmount} />
          <p className="hint">The relayer fee is taken out of this amount. Stellar locks 1 XLM of it as the account's reserve.</p>
          {hint && <Problem>{hint}</Problem>}
          {available === 0n && <a href={hrefOf("shield")}>Shield funds first</a>}
        </>
      )}
      <ConnectFacts />
      {problem && <Problem>{problem}</Problem>}
      <Decision
        key="fund"
        action={created === undefined ? "Create and fund" : "Fund"}
        trust={trust}
        isBlocked={isBusy || isWaiting || missing !== undefined || isTooSmall}
        onAccept={() => void attempt(fund)}
        onDecline={decline}
      >
        <p className="connect-caution" role="note">
          The public history shows that this account was funded from the pool. Using the same amount, or using it soon after, makes this account easier to link to your sealed balance.
        </p>
      </Decision>
    </>
  );
}

function ExistingAccount({ connection, state, snapshot, id, trust }: ChoiceProps) {
  const [chosen, setChosen] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const [isBusy, setIsBusy] = useState(false);
  const connect = async (address: string): Promise<void> => {
    setProblem(undefined);
    setIsBusy(true);
    try {
      await connection.connect(id, address);
    } catch (error) {
      setProblem(messageOf(error));
    } finally {
      setIsBusy(false);
    }
  };
  return (
    <>
      <AccountList accounts={snapshot.accounts} chosen={chosen} reloads={snapshot.ledger} used={state.used} onChoose={setChosen} />
      <ConnectFacts />
      {problem && <Problem>{problem}</Problem>}
      <Decision
        action="Connect"
        trust={trust}
        isBlocked={isBusy || chosen === undefined}
        onAccept={() => chosen !== undefined && void connect(chosen)}
        onDecline={() => connection.decline(id)}
      />
    </>
  );
}

function AccountChoice(props: ChoiceProps) {
  const [isNew, setIsNew] = useState(true);
  return (
    <section className="connect-request stack" aria-label="Connect request">
      <Title level={PANEL_LEVEL}>Choose an account</Title>
      <div className="connect-tiles" role="group" aria-label="Account for this app">
        <Tile title="New disposable account" detail="Recommended. One account per app." isSelected={isNew} onChoose={() => setIsNew(true)} />
        {props.snapshot.accounts.length > 0 && <Tile title="An account you have" detail="Apps that share an account can be linked." isSelected={!isNew} onChoose={() => setIsNew(false)} />}
      </div>
      {isNew ? <NewAccount {...props} /> : <ExistingAccount {...props} />}
    </section>
  );
}

interface ShieldBackProps {
  readonly parted: Parted;
  readonly snapshot: Snapshot;
  readonly onReview: (intent: Intent) => void;
  readonly onClose: () => void;
}

function ShieldBack({ parted: { address, origin, reason }, snapshot, onReview, onClose }: ShieldBackProps) {
  const [account] = useState(() => [{ index: 0, address }]);
  const [isAsked, setIsAsked] = useState(false);
  const state = useAccountStates(isAsked ? account : NO_ACCOUNTS, snapshot.ledger)[address];
  const free = spendable(state) ?? 0n;
  return (
    <section className="connect-request stack" aria-label="After the connection">
      <Title level={PANEL_LEVEL}>{readable(origin)} is not connected</Title>
      <p role="status">{readable(reason)}</p>
      {!isAsked && (
        <>
          <button type="button" className="primary" onClick={() => setIsAsked(true)}>
            Check what can go back
          </button>
          <p className="hint">This asks a Stellar server about {nameOf(snapshot, address)}, so that server learns its address together with your IP address.</p>
        </>
      )}
      {isAsked && state === undefined && <p>Reading the balance of {nameOf(snapshot, address)}…</p>}
      {state === "failed" && <Problem>The balance of {nameOf(snapshot, address)} could not be read.</Problem>}
      {state !== undefined && state !== "failed" && (
        <p>
          {free > 0n
            ? `${nameOf(snapshot, address)} can send ${describe(free, nativeAsset.id)} back to your sealed balance.`
            : `${nameOf(snapshot, address)} has no XLM that can go back to your sealed balance.`}
        </p>
      )}
      <p className="hint">Money still inside the app stays there. To take it out, connect this account to the app again. The reserve of about 1 XLM stays in the account.</p>
      {free > 0n && (
        <button type="button" className="primary" onClick={() => onReview({ kind: "shield", asset: nativeAsset.id, units: free, account: address })}>
          Shield back
        </button>
      )}
      <div className="row">
        <a href={hrefOf("accounts")}>Open accounts</a>
        <button type="button" className="quiet" onClick={onClose}>
          Close
        </button>
      </div>
    </section>
  );
}

interface PanelProps {
  readonly connection: Connection;
  readonly state: ConnectionState;
  readonly snapshot: Snapshot;
  readonly onReview: (intent: Intent) => void;
}

function OpenPanel({ connection, state, snapshot, onReview, open }: PanelProps & { readonly open: OpenRequest }) {
  const { remote, signer, address } = state;
  const { id, request } = open;
  const { asker } = remote;
  if (!asker) return null;
  return (
    <>
      <Asker asker={asker} open={open} />
      {request.kind === "connect" ? (
        <AccountChoice key={id} connection={connection} state={state} snapshot={snapshot} id={id} trust={asker.trust} onReview={onReview} />
      ) : (
        signer && (
          <Sign
            key={id}
            place="tab"
            level={PANEL_LEVEL}
            trust={asker.trust}
            signer={signer}
            request={request}
            accounts={snapshot.accounts}
            connected={address}
            onSigned={(xdr, summary) => connection.sign(id, xdr, request.address, summary)}
            onFailed={(error) => connection.fail(id, error)}
            onDecline={() => connection.decline(id)}
          />
        )
      )}
    </>
  );
}

function RequestPanel(props: PanelProps) {
  const { connection, state, snapshot, onReview } = props;
  const { remote, parted } = state;
  const { open, phase } = remote;
  if (open) return <OpenPanel {...props} open={open} />;
  if (parted) return <ShieldBack key={`${parted.address}/${parted.origin}`} parted={parted} snapshot={snapshot} onReview={onReview} onClose={() => connection.forgetParted()} />;
  return (
    <section className="connect-request stack" aria-label="No request">
      <h2 className="connect-title">No request waiting</h2>
      <p className="hint">{phase.kind === "linked" ? "The next request of the app appears here by itself." : "Connect an app first. Its requests appear here."}</p>
    </section>
  );
}

function ConnectedApp({ connection, state: { remote, address }, snapshot }: Omit<PanelProps, "onReview">) {
  const { asker, phase } = remote;
  if (!asker || address === undefined || (phase.kind !== "linked" && phase.kind !== "pairing")) return <p className="empty">No app is connected.</p>;
  return (
    <div className="connect-app">
      <div>
        <strong>{readable(asker.origin)}</strong>
        {asker.name !== undefined && (
          <p>
            Calls itself <bdi className="connect-claimed">{readable(asker.name)}</bdi>
          </p>
        )}
        <p className="hint">
          {nameOf(snapshot, address)}{" "}
          <ExplorerLink kind="account" id={address}>
            <code>{shorten(address)}</code>
          </ExplorerLink>
        </p>
        {phase.kind === "pairing" && <p role="status">Telling the app…</p>}
      </div>
      <button type="button" className="secondary" onClick={() => connection.disconnect()}>
        Disconnect
      </button>
      <p className="hint">Take your money out of the app before you disconnect.</p>
    </div>
  );
}

function History({ history }: Pick<ConnectionState, "history">) {
  if (history.length === 0) return <p className="empty">Nothing yet.</p>;
  return (
    <ol className="connect-history">
      {history.map(({ id, at, event, origin, text }) => (
        <li key={id}>
          <div>
            <strong>{event}</strong> <time dateTime={new Date(at).toISOString()}>{new Date(at).toLocaleTimeString()}</time>
          </div>
          <p>{readable(text)}</p>
          <p className="hint">{readable(origin)}</p>
        </li>
      ))}
    </ol>
  );
}

export function Connect({ connection, snapshot, onReview }: PageProps & { readonly connection: Connection }) {
  const state = useSyncExternalStore(connection.subscribe, connection.state);
  const { open, phase, asker } = state.remote;
  if (!hasWalletConnect) return <p className="sheet">WalletConnect is turned off in this copy of the wallet.</p>;
  const isLinked = state.address !== undefined && (phase.kind === "linked" || phase.kind === "pairing");
  return (
    <div className="connect-page" data-busy={open !== undefined || state.parted !== undefined}>
      <section className="sheet connect-link" aria-labelledby="connect-link">
        <h2 id="connect-link">Connect an app</h2>
        {isLinked || open ? (
          <p>One app at a time. {isLinked ? `Disconnect ${readable(asker?.origin ?? "this app")} to connect another.` : "Answer the request first."}</p>
        ) : (
          <LinkForm problem={phase.kind === "idle" ? phase.problem : undefined} isPairing={phase.kind === "pairing"} onPair={(link) => connection.pair(link)} onStop={() => connection.disconnect()} />
        )}
        <p className="hint">Keep this tab open while you use the app. Other pages of the wallet are fine. Locking the wallet or closing or reloading this tab ends the connection. After the tab is closed, the app may still show itself as connected. The wallet locks after 15 minutes without use.</p>
        <RelayNotice />
      </section>
      <section className="sheet connect-status" aria-labelledby="connect-status">
        <h2 id="connect-status">Status</h2>
        <dl className="summary-rows">
          <div>
            <dt>Connected apps</dt>
            <dd>{phase.kind === "linked" ? 1 : 0}</dd>
          </div>
          <div>
            <dt>Requests waiting</dt>
            <dd>{open ? 1 : 0}</dd>
          </div>
          <div>
            <dt>Network</dt>
            <dd>Stellar testnet</dd>
          </div>
        </dl>
      </section>
      <section className="sheet connect-panel" aria-label="Request">
        <RequestPanel connection={connection} state={state} snapshot={snapshot} onReview={onReview} />
      </section>
      <section className="sheet connect-apps" aria-labelledby="connect-apps">
        <h2 id="connect-apps">Connected app</h2>
        <ConnectedApp connection={connection} state={state} snapshot={snapshot} />
      </section>
      <section className="sheet connect-log" aria-labelledby="connect-log">
        <h2 id="connect-log">History</h2>
        <History history={state.history} />
        <p className="hint">Only this session. The list is cleared when you lock the wallet or close this tab.</p>
      </section>
    </div>
  );
}
