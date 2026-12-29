import { useEffect, useState } from "react";
import type { SignRequest } from "../../../connect/src/protocol";
import type { DisposableAccount } from "../wallet/protocol";
import type { ContractCall, Detail, Review, Step } from "./api";
import { Problem } from "../ui/common";
import { Decision, type Place, Title, readable } from "./parts";
import type { Signer } from "./signer";
import type { Trust } from "./source";

const TITLES: Record<SignRequest["kind"], string> = { transaction: "Sign a transaction", authEntry: "Sign an authorization" };
const EFFECTS: Record<SignRequest["kind"], string> = {
  transaction: "If you approve, the app gets this transaction signed and can send it to the network.",
  authEntry: "If you approve, the app gets a signed permission and can use it in a transaction to make the calls below.",
};

function Details({ details }: { details: readonly Detail[] }) {
  if (details.length === 0) return null;
  return (
    <dl className="connect-details">
      {details.map(({ label, value }, position) => (
        <div key={position}>
          <dt>{readable(label)}</dt>
          <dd>{readable(value)}</dd>
        </div>
      ))}
    </dl>
  );
}

function Calls({ calls, label }: { calls: readonly ContractCall[]; label: string }) {
  if (calls.length === 0) return null;
  return (
    <ul className="connect-calls" aria-label={label}>
      {calls.map((call, position) => (
        <li key={position}>
          <p>
            Calls <code className="connect-function">{readable(call.name)}</code> on contract <code>{readable(call.contract)}</code>
          </p>
          {call.asks.length > 0 && <p>Asks Blend to: {readable(call.asks.join("; "))}</p>}
          {call.arguments.length > 0 && (
            <ol className="connect-arguments" aria-label="Arguments">
              {call.arguments.map((argument, order) => (
                <li key={order}>
                  <code>{readable(argument)}</code>
                </li>
              ))}
            </ol>
          )}
          <Calls calls={call.calls} label="Calls made inside this call" />
        </li>
      ))}
    </ul>
  );
}

function StepItem({ step, position }: { step: Step; position: number }) {
  return (
    <li data-step={position + 1}>
      <h2>
        {position + 1}. {readable(step.title)}
      </h2>
      {step.danger !== undefined && <p className="problem">{readable(step.danger)}</p>}
      <Details details={step.details} />
      <Calls calls={step.calls} label="Contract calls" />
    </li>
  );
}

function dangerSummary(steps: readonly Step[]): string | undefined {
  const risky = steps.flatMap(({ danger }, position) => (danger === undefined ? [] : [position + 1]));
  if (risky.length === 0) return undefined;
  return `Read the warning in ${risky.length === 1 ? "step" : "steps"} ${risky.join(", ")} before you approve.`;
}

interface SignProps {
  readonly place: Place;
  readonly trust: Trust;
  readonly signer: Signer;
  readonly request: SignRequest;
  readonly accounts: readonly DisposableAccount[];
  readonly connected: string | undefined;
  readonly onSigned: (xdr: string) => void;
  readonly onFailed: (error: unknown) => void;
  readonly onDecline: () => void;
}

export function Sign({ place, trust, signer, request, accounts, connected, onSigned, onFailed, onDecline }: SignProps) {
  const [review, setReview] = useState<Review>();
  const [isSigning, setIsSigning] = useState(false);
  useEffect(() => {
    let isCurrent = true;
    signer.review(request).then(
      (found) => isCurrent && setReview(found),
      (error: unknown) => isCurrent && onFailed(error),
    );
    return () => {
      isCurrent = false;
    };
  }, [signer, request]);
  const approve = (): void => {
    setIsSigning(true);
    signer.sign(request).then(onSigned, onFailed);
  };
  if (!review) {
    return (
      <section className="sheet stack" aria-label="Signing request">
        <Title>{TITLES[request.kind]}</Title>
        <p role="status">Reading the request…</p>
        <div className="connect-decision">
          <button type="button" className="secondary" onClick={onDecline}>
            Decline
          </button>
        </div>
      </section>
    );
  }
  const account = accounts.find(({ address }) => address === review.address);
  const warning = dangerSummary(review.steps);
  return (
    <section className="sheet stack" aria-label="Signing request">
      <Title>{TITLES[request.kind]}</Title>
      <p>{EFFECTS[request.kind]}</p>
      <div className="connect-signer">
        <span className="field-label">Signs with {account ? `account ${account.index + 1}` : "the account"}</span>
        <code>{readable(review.address)}</code>
      </div>
      {!account && <Problem>This account is not in this wallet, so you can only decline. The app is not told why.</Problem>}
      {account && review.address !== connected && (
        <p className="connect-note" role="note">
          This {place} has not connected this account to this app since it was opened. Check that it is the account you use there.
        </p>
      )}
      <Details details={review.details} />
      <ol className="connect-steps" aria-label="Steps">
        {review.steps.map((step, position) => (
          <StepItem key={position} step={step} position={position} />
        ))}
      </ol>
      {warning && <p className="problem">{warning}</p>}
      <Decision action={isSigning ? "Signing…" : "Approve"} trust={trust} isBlocked={isSigning || !account} onAccept={approve} onDecline={onDecline} />
    </section>
  );
}
