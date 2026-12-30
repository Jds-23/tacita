import { useEffect, useState } from "react";
import type { SignRequest } from "../../../connect/src/protocol";
import type { DisposableAccount } from "../wallet/protocol";
import type { ContractCall, Detail, Review, SigningApi, Step } from "./api";
import { Problem } from "../ui/common";
import { Decision, type Level, type Place, Title, readable } from "./parts";
import type { Trust } from "./source";

const MAXIMUM_NAMED_STEPS = 5;
const MAXIMUM_SUMMARY_LENGTH = 200;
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

const isShown = ({ isNotable }: Detail): boolean => isNotable === true;
const isFolded = (entry: Detail): boolean => !isShown(entry);

function StepItem({ step, position, level }: { step: Step; position: number; level: Level }) {
  const number = position + 1;
  const Heading = level === 1 ? "h2" : "h3";
  const [line = step.title, ...inner] = step.plain ?? [];
  const folded = step.details.filter(isFolded);
  return (
    <li data-step={number}>
      <Heading>
        {number}. {readable(line)}
      </Heading>
      {inner.map((text, order) => (
        <p key={order}>As part of this: {readable(text)}</p>
      ))}
      {step.danger !== undefined && <p className="connect-flag">This step has a warning, shown above.</p>}
      {!step.plain && <p className="connect-note">This wallet has no plain words for this step.</p>}
      <Details details={step.details.filter(isShown)} />
      {folded.length + step.calls.length > 0 && (
        <details open={!step.plain}>
          <summary>Details of step {number}</summary>
          <Details details={folded} />
          <Calls calls={step.calls} label="Contract calls" />
        </details>
      )}
    </li>
  );
}

const stepNames = (steps: readonly number[]): string => `${steps.length === 1 ? "step" : "steps"} ${steps.join(", ")}`;

const shortStepNames = (steps: readonly number[]): string =>
  steps.length > MAXIMUM_NAMED_STEPS ? `${stepNames(steps.slice(0, MAXIMUM_NAMED_STEPS))} and ${steps.length - MAXIMUM_NAMED_STEPS} more` : stepNames(steps);

function summaryOf([first, ...rest]: readonly Step[]): string {
  if (!first) return "";
  const line = (first.plain?.[0] ?? first.title).slice(0, MAXIMUM_SUMMARY_LENGTH);
  return rest.length > 0 ? `${line}, and ${rest.length} more` : line;
}

const numbersOf = (steps: readonly Step[], isMeant: (step: Step) => boolean): number[] => steps.flatMap((step, position) => (isMeant(step) ? [position + 1] : []));

function warningsOf(steps: readonly Step[]): ReadonlyMap<string, readonly number[]> {
  const warnings = new Map<string, readonly number[]>();
  steps.forEach(({ danger }, position) => {
    if (danger !== undefined) warnings.set(danger, [...(warnings.get(danger) ?? []), position + 1]);
  });
  return warnings;
}

interface SignProps {
  readonly place: Place;
  readonly level?: Level;
  readonly trust: Trust;
  readonly signer: SigningApi;
  readonly request: SignRequest;
  readonly accounts: readonly DisposableAccount[];
  readonly connected: string | undefined;
  readonly onSigned: (xdr: string, summary: string) => void;
  readonly onFailed: (error: unknown) => void;
  readonly onDecline: () => void;
}

export function Sign({ place, level = 1, trust, signer, request, accounts, connected, onSigned, onFailed, onDecline }: SignProps) {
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
  if (!review) {
    return (
      <section className="sheet stack" aria-label="Signing request">
        <Title level={level}>{TITLES[request.kind]}</Title>
        <p role="status">Reading the request…</p>
        <div className="connect-bar">
          <div className="connect-decision">
            <button type="button" className="secondary" onClick={onDecline}>
              Decline
            </button>
          </div>
        </div>
      </section>
    );
  }
  const approve = (): void => {
    setIsSigning(true);
    signer.sign(request).then((xdr) => onSigned(xdr, summaryOf(review.steps)), onFailed);
  };
  const account = accounts.find(({ address }) => address === review.address);
  const warnings = [...warningsOf(review.steps)];
  const flagged = numbersOf(review.steps, ({ danger }) => danger !== undefined);
  const unexplained = numbersOf(review.steps, ({ plain }) => plain === undefined);
  const hidden = review.details.filter(isFolded);
  return (
    <section className="sheet stack" aria-label="Signing request">
      <Title level={level}>{TITLES[request.kind]}</Title>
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
      {warnings.length > 0 && (
        <ul className="connect-warnings" aria-label="Warnings">
          {warnings.map(([text, steps]) => (
            <li key={text} className="problem">
              <strong>Warning for {stepNames(steps)}.</strong> {readable(text)}
            </li>
          ))}
        </ul>
      )}
      <Details details={review.details.filter(isShown)} />
      <ol className="connect-steps" aria-label="Steps">
        {review.steps.map((step, position) => (
          <StepItem key={position} step={step} position={position} level={level} />
        ))}
      </ol>
      {hidden.length > 0 && (
        <details>
          <summary>Details of the whole request</summary>
          <Details details={hidden} />
        </details>
      )}
      <Decision action={isSigning ? "Signing…" : "Approve"} trust={trust} isBlocked={isSigning || !account} mustReadAll onAccept={approve} onDecline={onDecline}>
        {flagged.length > 0 && <p className="connect-flag">Read the warning for {shortStepNames(flagged)} before you approve.</p>}
        {unexplained.length > 0 && <p className="connect-flag">This wallet cannot explain {shortStepNames(unexplained)}. Read all of it before you approve.</p>}
        {(review.fee !== undefined || review.steps.length > 1) && (
          <p className="connect-total">
            {review.steps.length > 1 && <span>{review.steps.length} steps</span>}
            {review.fee !== undefined && <span>Maximum fee {readable(review.fee)}</span>}
          </p>
        )}
      </Decision>
    </section>
  );
}
