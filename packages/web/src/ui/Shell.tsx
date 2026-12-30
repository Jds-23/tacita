import { type ReactNode, useEffect, useRef, useState } from "react";
import { hasWalletConnect } from "../config";
import { shorten } from "../disclosure";
import { RECONNECTING } from "../errors";
import { PRODUCT_NAME } from "../product";
import type { Session, SyncState } from "../session";
import type { Snapshot } from "../wallet/protocol";
import { Problem } from "./common";
import {
  AccountsIcon,
  ActivityIcon,
  ConnectIcon,
  LockIcon,
  MenuIcon,
  OverviewIcon,
  ReceiveIcon,
  SealIcon,
  SendIcon,
  SettingsIcon,
  ShieldIcon,
  SidebarIcon,
  SwapIcon,
  UnshieldIcon,
} from "./icons";
import { type Page, hrefOf } from "./route";

const COLLAPSED_KEY = "sidebar";
const COLLAPSED = "collapsed";
const EXPANDED = "expanded";
const NAVIGATION_ID = "navigation";
const ID_LENGTH = 6;

interface Entry {
  readonly label: string;
  readonly lead: string;
  readonly Icon: () => ReactNode;
}

const ENTRIES: Record<Page, Entry> = {
  overview: { label: "Overview", lead: "What you hold in the pool.", Icon: OverviewIcon },
  send: { label: "Send", lead: "Pay a private address or a public Stellar account from your sealed balance.", Icon: SendIcon },
  receive: { label: "Receive", lead: "Give out a private or a public address to be paid.", Icon: ReceiveIcon },
  shield: { label: "Shield", lead: "Deposit public funds into your sealed balance.", Icon: ShieldIcon },
  unshield: { label: "Unshield", lead: "Withdraw from your sealed balance to a public Stellar account.", Icon: UnshieldIcon },
  swap: { label: "Swap", lead: "Trade from your sealed balance on Soroswap.", Icon: SwapIcon },
  connect: { label: "Connect", lead: "Use a disposable account in another Stellar app.", Icon: ConnectIcon },
  accounts: { label: "Accounts", lead: "Disposable Stellar accounts, for use in other apps.", Icon: AccountsIcon },
  activity: { label: "Activity", lead: "Your own record, and what everyone else can read.", Icon: ActivityIcon },
  settings: { label: "Settings", lead: "Seed, appearance and network.", Icon: SettingsIcon },
};

const MOVES: readonly Page[] = ["send", "receive", "shield", "unshield", "swap"];

function syncText(sync: SyncState, ledger: number): string {
  if (sync.kind === "reconnecting") return RECONNECTING;
  if (sync.kind === "failed") return "Not up to date";
  if (ledger === 0) return "Reading the pool";
  const source = sync.kind === "current" && sync.source === "Stellar RPC" ? ", history from RPC" : "";
  return `Ledger ${ledger}${source}`;
}

function WaitingBadge() {
  return (
    <span className="badge">
      <span aria-hidden="true">1</span>
      <span className="visually-hidden">, 1 request waiting</span>
    </span>
  );
}

function PageLink({ page, current, isWaiting = false }: { page: Page; current: Page; isWaiting?: boolean }) {
  const { label, Icon } = ENTRIES[page];
  return (
    <li>
      <a href={hrefOf(page)} title={label} aria-current={page === current ? "page" : undefined}>
        <Icon />
        <span className="nav-label">{label}</span>
        {isWaiting && <WaitingBadge />}
      </a>
    </li>
  );
}

function PageGroup({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <div className="nav-group">
      {title && <h2 className="nav-title">{title}</h2>}
      <ul>{children}</ul>
    </div>
  );
}

function Sidebar({ current, addressId, isWaiting, onNavigate }: { current: Page; addressId: string; isWaiting: boolean; onNavigate: () => void }) {
  return (
    <div className="sidebar">
      <div className="sidebar-head">
        <span className="wordmark">
          <SealIcon /> <span className="nav-label">{PRODUCT_NAME}</span>
        </span>
        <code className="nav-label" title={addressId}>
          ID {shorten(addressId, ID_LENGTH)}
        </code>
      </div>
      <nav id={NAVIGATION_ID} aria-label="Pages" onClick={onNavigate}>
        <PageGroup>
          <PageLink page="overview" current={current} />
        </PageGroup>
        <PageGroup title="Move money">
          {MOVES.map((page) => (
            <PageLink key={page} page={page} current={current} />
          ))}
        </PageGroup>
        {hasWalletConnect && (
          <PageGroup title="Apps">
            <PageLink page="connect" current={current} isWaiting={isWaiting} />
          </PageGroup>
        )}
        <PageGroup title="Manage">
          <PageLink page="accounts" current={current} />
          <PageLink page="activity" current={current} />
          <PageLink page="settings" current={current} />
        </PageGroup>
      </nav>
      <p className="sidebar-note nav-label">Unaudited testnet prototype. Use test tokens only.</p>
    </div>
  );
}

function PageTitle({ page, isWaiting }: { page: Page; isWaiting: boolean }) {
  const { label, lead } = ENTRIES[page];
  const heading = useRef<HTMLHeadingElement>(null);
  const shown = useRef(page);
  useEffect(() => {
    const previous = document.title;
    document.title = `${isWaiting ? "Request waiting" : label} · ${PRODUCT_NAME}`;
    return () => {
      document.title = previous;
    };
  }, [label, isWaiting]);
  useEffect(() => {
    if (shown.current === page) return;
    shown.current = page;
    window.scrollTo(0, 0);
    heading.current?.focus({ preventScroll: true });
  }, [page]);
  return (
    <div className="page-title">
      <h1 ref={heading} tabIndex={-1}>
        {label}
      </h1>
      <p>{lead}</p>
    </div>
  );
}

interface ShellProps {
  readonly session: Session;
  readonly snapshot: Snapshot;
  readonly sync: SyncState;
  readonly page: Page;
  readonly isWaiting: boolean;
  readonly children: ReactNode;
}

export function Shell({ session, snapshot, sync, page, isWaiting, children }: ShellProps) {
  const [isCollapsed, setIsCollapsed] = useState(() => localStorage.getItem(COLLAPSED_KEY) === COLLAPSED);
  const [isMenuOpen, setIsMenuOpen] = useState(false);
  const closeMenu = (): void => setIsMenuOpen(false);
  const collapse = (): void => {
    localStorage.setItem(COLLAPSED_KEY, isCollapsed ? EXPANDED : COLLAPSED);
    setIsCollapsed(!isCollapsed);
  };
  useEffect(closeMenu, [page]);
  return (
    <div className="shell" data-collapsed={isCollapsed} data-menu={isMenuOpen}>
      <header className="topbar">
        <button type="button" className="icon-button sidebar-toggle" onClick={collapse} aria-expanded={!isCollapsed} aria-controls={NAVIGATION_ID} aria-label="Full sidebar">
          <SidebarIcon />
        </button>
        <button type="button" className="icon-button menu-toggle" onClick={() => setIsMenuOpen(!isMenuOpen)} aria-expanded={isMenuOpen} aria-controls={NAVIGATION_ID} aria-label="Menu">
          <MenuIcon />
        </button>
        <span className="network">Testnet</span>
        <span className="sync" data-state={sync.kind} role={sync.kind === "reconnecting" ? "status" : undefined}>
          {syncText(sync, snapshot.ledger)}
        </span>
        <div className="shortcuts" role="group" aria-label="Shortcuts">
          <a className="button quiet" href={hrefOf("receive")} onClick={closeMenu}>
            Receive
          </a>
          <a className="button primary" href={hrefOf("send")} onClick={closeMenu}>
            Send
          </a>
          {hasWalletConnect && (
            <a className="button quiet" href={hrefOf("connect")} onClick={closeMenu}>
              Connect
              {isWaiting && <WaitingBadge />}
            </a>
          )}
        </div>
        <button type="button" className="icon-button" onClick={() => session.lock()} aria-label="Lock" title="Lock">
          <LockIcon />
        </button>
      </header>
      <Sidebar current={page} addressId={snapshot.addressId} isWaiting={isWaiting} onNavigate={closeMenu} />
      <main>
        <PageTitle page={page} isWaiting={isWaiting} />
        <p className="visually-hidden" role="status">
          {isWaiting && "An app is waiting for your answer on the Connect page."}
        </p>
        {sync.kind === "failed" && (
          <Problem>
            {sync.message} Balances may be out of date.{" "}
            <button type="button" className="text-button" onClick={() => void session.sync().catch(() => undefined)}>
              Try again
            </button>
          </Problem>
        )}
        {children}
      </main>
    </div>
  );
}
