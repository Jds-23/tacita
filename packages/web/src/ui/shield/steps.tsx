import { disclose } from "../../disclosure";
import type { Intent } from "../../operation";
import { Envelope } from "../Envelope";
import { Summary, type SummaryRow } from "../flow/Flow";
import type { PageProps } from "../pages/page";

export const STEPS = ["Choose where from", "Select an asset", "Enter the details"] as const;

interface SideProps {
  readonly title: string;
  readonly position: number;
  readonly rows: readonly SummaryRow[];
  readonly note?: string;
  readonly intent: Intent;
  readonly snapshot: PageProps["snapshot"];
}

export function Side({ title, position, rows, note, intent, snapshot }: SideProps) {
  return (
    <>
      <Summary title={title} status="Draft" steps={STEPS} position={position} rows={rows} note={note} />
      <Envelope disclosure={disclose(intent, snapshot.crowd[intent.asset] ?? 0, undefined, snapshot.publicAddress)} seed={snapshot.addressId} />
    </>
  );
}
