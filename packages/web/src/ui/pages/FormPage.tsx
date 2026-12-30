import { type FormEvent, type ReactNode, useState } from "react";
import { hasFaucet } from "../../config";
import { disclose } from "../../disclosure";
import { Problem } from "../common";
import { type Draft, type FormKind, draftProblem, emptyDraft, toIntent } from "../draft";
import { Envelope } from "../Envelope";
import { Faucet } from "../Faucet";
import type { FormProps } from "../Forms";
import { type PageProps, availableOf } from "./page";

export function FormPage({ kind, Form, session, snapshot, publicAccount, onPublicAccount, onReview }: PageProps & { kind: FormKind; Form: (props: FormProps) => ReactNode }) {
  const [draft, setDraft] = useState<Draft>(() => ({ ...emptyDraft(kind), account: publicAccount }));
  const [problem, setProblem] = useState<string>();
  const available = availableOf(snapshot, draft.asset);
  const intent = toIntent(draft);
  const change = (changes: Partial<Draft>): void => {
    setProblem(undefined);
    if (changes.account) onPublicAccount(changes.account);
    setDraft((previous) => ({ ...previous, ...changes }));
  };
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    const found = draftProblem(draft, available, snapshot.addressId);
    setProblem(found);
    if (!found) onReview(intent);
  };
  return (
    <div className="work">
      <section className="sheet" aria-label="New transaction">
        {hasFaucet && kind === "deposit" && <Faucet request={snapshot.faucetRequest} onStart={onReview} />}
        <form onSubmit={submit} className="stack" noValidate>
          <Form draft={draft} available={available} session={session} change={change} />
          {problem && <Problem>{problem}</Problem>}
          <button type="submit" className="primary">
            Review
          </button>
        </form>
      </section>
      <Envelope disclosure={disclose(intent, snapshot.crowd[draft.asset] ?? 0)} seed={snapshot.addressId} />
    </div>
  );
}
