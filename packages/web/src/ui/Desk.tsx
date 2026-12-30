import { type ReactNode, useState } from "react";
import type { Connection } from "../connect/connection";
import type { Intent } from "../operation";
import type { Session } from "../session";
import type { Snapshot } from "../wallet/protocol";
import { Accounts } from "./pages/Accounts";
import { Connect } from "./pages/Connect";
import { Overview } from "./pages/Overview";
import type { PageProps } from "./pages/page";
import { Receive } from "./pages/Receive";
import { Send } from "./pages/Send";
import { Shield } from "./pages/Shield";
import { Swap } from "./pages/Swap";
import { Record } from "./Record";
import { Review } from "./Review";
import type { Page, Route } from "./route";
import { Settings } from "./Settings";

const VIEWS: Record<Exclude<Page, "connect">, (props: PageProps) => ReactNode> = {
  overview: Overview,
  send: Send,
  receive: Receive,
  shield: (props) => <Shield {...props} direction="shield" />,
  unshield: (props) => <Shield {...props} direction="unshield" />,
  swap: Swap,
  accounts: Accounts,
  activity: Record,
  settings: Settings,
};

interface DeskProps {
  readonly session: Session;
  readonly connection: Connection;
  readonly snapshot: Snapshot;
  readonly route: Route;
  readonly isCurrent: boolean;
}

export function Desk({ session, connection, snapshot, route, isCurrent }: DeskProps) {
  const [reviewed, setReviewed] = useState<Intent>();
  const [publicAccount, setPublicAccount] = useState(snapshot.publicAddress);
  const [finished, setFinished] = useState(0);
  const close = (isDone: boolean): void => {
    setReviewed(undefined);
    if (isDone) setFinished((count) => count + 1);
  };
  const { page, detail } = route;
  const props: PageProps = { session, snapshot, detail, isCurrent, publicAccount, onPublicAccount: setPublicAccount, onReview: setReviewed };
  const View = page === "connect" ? undefined : VIEWS[page];
  const key = `${page}/${finished}`;
  return (
    <>
      {View ? <View key={key} {...props} /> : <Connect key={key} {...props} connection={connection} />}
      {reviewed && <Review session={session} snapshot={snapshot} intent={reviewed} onClose={close} />}
    </>
  );
}
