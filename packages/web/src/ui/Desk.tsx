import { type ReactNode, useState } from "react";
import type { Intent } from "../operation";
import type { Session } from "../session";
import type { Snapshot } from "../wallet/protocol";
import { Accounts } from "./pages/Accounts";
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

const VIEWS: Record<Page, (props: PageProps) => ReactNode> = {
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
  readonly snapshot: Snapshot;
  readonly route: Route;
  readonly isCurrent: boolean;
}

export function Desk({ session, snapshot, route, isCurrent }: DeskProps) {
  const [reviewed, setReviewed] = useState<Intent>();
  const [publicAccount, setPublicAccount] = useState(snapshot.publicAddress);
  const [finished, setFinished] = useState(0);
  const View = VIEWS[route.page];
  const close = (isDone: boolean): void => {
    setReviewed(undefined);
    if (isDone) setFinished((count) => count + 1);
  };
  return (
    <>
      <View
        key={`${route.page}/${finished}`}
        session={session}
        snapshot={snapshot}
        detail={route.detail}
        isCurrent={isCurrent}
        publicAccount={publicAccount}
        onPublicAccount={setPublicAccount}
        onReview={setReviewed}
      />
      {reviewed && <Review session={session} snapshot={snapshot} intent={reviewed} onClose={close} />}
    </>
  );
}
