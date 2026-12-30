import type { Intent } from "../../operation";
import type { Session } from "../../session";
import type { Snapshot } from "../../wallet/protocol";

export interface PageProps {
  readonly session: Session;
  readonly snapshot: Snapshot;
  readonly detail: string;
  readonly isCurrent: boolean;
  readonly publicAccount: string;
  readonly onPublicAccount: (address: string) => void;
  readonly onReview: (intent: Intent) => void;
}

export const availableOf = (snapshot: Snapshot, asset: number): bigint => BigInt(snapshot.balances.find((entry) => entry.asset === asset)?.available ?? "0");

export const pendingOf = (snapshot: Snapshot, asset: number): bigint => BigInt(snapshot.balances.find((entry) => entry.asset === asset)?.pending ?? "0");

export const isEmptyWallet = (snapshot: Snapshot): boolean => snapshot.balances.every(({ available, pending }) => BigInt(available) + BigInt(pending) === 0n);
