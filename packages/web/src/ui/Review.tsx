import { useEffect, useRef, useState } from "react";
import { describe } from "../amount";
import { WALLET_NAME } from "../chain/account";
import { disclose, settleDisclosure } from "../disclosure";
import { RECONNECTING, RECONNECT_MILLISECONDS, isOutage, messageOf } from "../errors";
import { type Intent, type Plan, type Receipt, type Report, type Step, Waiting, deliver, planOperation, runOperation, stepsOf, watchSpend } from "../operation";
import type { Session } from "../session";
import type { Snapshot } from "../wallet/protocol";
import { ExplorerLink, Problem } from "./common";
import { Dialog } from "./Dialog";
import { Envelope, Postmark } from "./Envelope";
import { CheckIcon } from "./icons";

type Stage =
  | { readonly kind: "planning"; readonly isReconnecting?: boolean }
  | { readonly kind: "ready"; readonly plan: Plan }
  | { readonly kind: "running"; readonly plan: Plan; readonly step: Step }
  | { readonly kind: "done"; readonly plan: Plan; readonly receipt: Receipt }
  | { readonly kind: "waiting"; readonly plan: Plan; readonly reason: Waiting }
  | { readonly kind: "failed"; readonly error: unknown };

const BYTES_PER_KILOBYTE = 1_000;

const STEP_LABELS: Record<Step, string> = {
  ask: "The faucet signs and sends the deposit",
  build: "Choose notes and build the statement",
  prove: "Create the proof in this browser",
  check: "Check the proof before it leaves",
  sign: `Sign in ${WALLET_NAME}`,
  signHere: "Sign with the key of this account",
  submit: "Hand over the transaction",
  confirm: "Submitted. Waiting to see it in the pool",
};

const ACTIONS: Record<Intent["kind"], string> = {
  faucet: "Get test funds",
  deposit: `Sign in ${WALLET_NAME}`,
  transfer: "Prove and send",
  withdraw: "Prove and withdraw",
  fund: "Prove and fund",
  shield: "Shield back",
  swap: "Prove and swap",
};

const ASKING_RELAYER = "Checking the pool and asking the relayer for its terms…";
const PLANNING: Record<Intent["kind"], string> = {
  faucet: "Checking the faucet and the pool…",
  deposit: "Checking the account and the pool…",
  transfer: ASKING_RELAYER,
  withdraw: ASKING_RELAYER,
  fund: ASKING_RELAYER,
  shield: "Checking the account and the pool…",
  swap: ASKING_RELAYER,
};

const DONE: Record<Intent["kind"], string> = { faucet: "Received", deposit: "Deposited", transfer: "Sent", withdraw: "Withdrawn", fund: "Funded", shield: "Shielded", swap: "Swapped" };

const mergesLeft = (plan: Plan): number => (plan.kind === "spend" ? plan.mergesLeft : 0);

function actionOf(plan: Plan): string {
  if (mergesLeft(plan) > 0) return "Prove and merge";
  return plan.kind === "deposit" && plan.signer === "publicAccount" ? "Sign and shield" : ACTIONS[plan.intent.kind];
}

function boughtIn(receipt: Receipt, snapshot: Snapshot): string | undefined {
  const entry = snapshot.history.find(({ transaction }) => transaction === receipt.transaction);
  return entry?.kind === "swapped" ? describe(entry.got, entry.asset_out) : undefined;
}

function outcomeOf(plan: Plan, receipt: Receipt, snapshot: Snapshot): string {
  if (mergesLeft(plan) > 0) return "Notes merged";
  const bought = boughtIn(receipt, snapshot);
  if (bought) return `You bought ${bought}`;
  const { kind, units, asset } = plan.intent;
  return `${DONE[kind]} ${describe(units, asset)}`;
}

function titleOf(stage: Stage, snapshot: Snapshot, isFaucet: boolean): string {
  switch (stage.kind) {
    case "planning":
    case "ready":
      return isFaucet ? "Getting test funds" : "Before you confirm";
    case "running":
      return isFaucet ? "Getting test funds" : "Working";
    case "done":
      return outcomeOf(stage.plan, stage.receipt, snapshot);
    case "failed":
      return isFaucet ? "Not received yet" : "It did not go through";
    case "waiting":
      return "Waiting, not confirmed";
  }
}

function Steps({ plan, step }: { plan: Plan; step?: Step }) {
  const steps = stepsOf(plan);
  const position = step ? steps.indexOf(step) : -1;
  const stateOf = (index: number): string => (index < position ? "done" : index === position ? "now" : "next");
  return (
    <ol className="steps" aria-label={step ? "Progress" : "What happens next"}>
      {steps.map((name, index) => (
        <li key={name} data-state={stateOf(index)} aria-current={index === position ? "step" : undefined}>
          <span className="step-mark">{index < position && <CheckIcon />}</span>
          {STEP_LABELS[name]}
        </li>
      ))}
    </ol>
  );
}

function ReceiptLines({ receipt }: { receipt: Receipt }) {
  return (
    <dl className="quote-lines">
      <div>
        <dt>Transaction</dt>
        <dd>
          <ExplorerLink kind="tx" id={receipt.transaction} />
        </dd>
      </div>
      {receipt.proof && (
        <div>
          <dt>Proof</dt>
          <dd>
            {(receipt.proof.bytes / BYTES_PER_KILOBYTE).toFixed(1)} kB, made here in {receipt.proof.milliseconds} ms
          </dd>
        </div>
      )}
    </dl>
  );
}

function WaitingNotice({ reason, onResend }: { reason: Waiting; onResend: () => void }) {
  return (
    <div className="stack">
      <Problem>{reason.message}</Problem>
      <p>
        The relayer may still hold this proof and can submit it until ledger {reason.expiryLedger}. Your notes stay reserved until then. Do not make this payment again
        from other notes, or you may pay twice.
      </p>
      <p>Sending the same proof again is safe: it spends the same notes, so only one can land.</p>
      <button type="button" className="primary" onClick={onResend}>
        Send the same proof again
      </button>
    </div>
  );
}

interface ReviewProps {
  readonly session: Session;
  readonly snapshot: Snapshot;
  readonly intent: Intent;
  readonly onClose: (isDone: boolean) => void;
}

export function Review({ session, snapshot, intent, onClose }: ReviewProps) {
  const [stage, setStage] = useState<Stage>({ kind: "planning" });
  const isFaucet = intent.kind === "faucet";

  const retry = useRef<ReturnType<typeof setTimeout>>(undefined);
  const isOpen = useRef(true);

  const attempt = (): void => {
    planOperation(session, intent).then(
      (ready) => {
        if (!isFaucet) return setStage({ kind: "ready", plan: ready });
        if (isOpen.current) void run(ready, (report) => runOperation(session, ready, report));
      },
      (error: unknown) => {
        if (!isOutage(error)) return setStage({ kind: "failed", error });
        if (!isOpen.current) return;
        setStage({ kind: "planning", isReconnecting: true });
        retry.current = setTimeout(attempt, RECONNECT_MILLISECONDS);
      },
    );
  };
  const plan = (): void => {
    setStage({ kind: "planning" });
    attempt();
  };
  useEffect(() => {
    isOpen.current = true;
    plan();
    return () => {
      isOpen.current = false;
      clearTimeout(retry.current);
    };
  }, []);

  const run = async (ready: Plan, action: (report: Report) => Promise<Receipt>): Promise<void> => {
    try {
      const receipt = await action((step) => {
        session.touch();
        setStage({ kind: "running", plan: ready, step });
      });
      setStage({ kind: "done", plan: ready, receipt });
    } catch (error) {
      if (!(error instanceof Waiting)) return setStage({ kind: "failed", error });
      setStage({ kind: "waiting", plan: ready, reason: error });
      watchSpend(session, error.proved).then(
        (receipt) => setStage({ kind: "done", plan: ready, receipt }),
        (expired: unknown) => setStage((now) => (now.kind === "waiting" ? { kind: "failed", error: expired } : now)),
      );
    }
  };

  const close = (): void => onClose(stage.kind === "done" || stage.kind === "running" || stage.kind === "waiting");
  const title = titleOf(stage, snapshot, isFaucet);
  if (stage.kind === "failed") {
    return (
      <Dialog title={title} onClose={close}>
        <div className="stack">
          <Problem>{messageOf(stage.error)}</Problem>
          <button type="button" className="primary" onClick={plan}>
            {isFaucet ? "Try again" : "Review again"}
          </button>
        </div>
      </Dialog>
    );
  }
  const planned = stage.kind === "planning" ? undefined : stage.plan;
  const merges = planned ? mergesLeft(planned) : 0;
  const disclosure = disclose(intent, snapshot.crowd[intent.asset] ?? 0, planned, snapshot.publicAddress);
  return (
    <Dialog title={title} isWide isBusy={stage.kind === "running" && stage.step !== "confirm" && !isFaucet} onClose={close}>
      <div className="review-body" data-stage={stage.kind}>
        <Envelope
          disclosure={stage.kind === "done" ? settleDisclosure(disclosure, stage.receipt.ledger, boughtIn(stage.receipt, snapshot)) : disclosure}
          seed={snapshot.addressId}
          stamp={stage.kind === "done" ? <Postmark ledger={stage.receipt.ledger} /> : undefined}
        />
        <div className="review-side">
          {stage.kind === "planning" && (
            <p role="status">{stage.isReconnecting ? `${RECONNECTING}. This continues by itself.` : PLANNING[intent.kind]}</p>
          )}
          {stage.kind === "ready" && merges > 0 && (
            <p>
              This amount is spread over too many notes. Merge them first: {merges} private {merges === 1 ? "transfer" : "transfers"} to yourself, without a fee.
            </p>
          )}
          {stage.kind === "ready" && <Steps plan={stage.plan} />}
          {stage.kind === "ready" && (
            <button type="button" className="primary confirm" onClick={() => void run(stage.plan, (report) => runOperation(session, stage.plan, report))}>
              {actionOf(stage.plan)}
            </button>
          )}
          {stage.kind === "running" && (
            <div role="status">
              <Steps plan={stage.plan} step={stage.step} />
              {stage.step === "sign" && <p className="hint steps-note">Confirm in the {WALLET_NAME} window. If {WALLET_NAME} is locked, it asks for its password first.</p>}
              {stage.step === "confirm" && <p className="hint steps-note">You can close this. Your balance updates when the pool shows the transaction.</p>}
            </div>
          )}
          {stage.kind === "waiting" && (
            <WaitingNotice reason={stage.reason} onResend={() => void run(stage.plan, (report) => deliver(session, stage.reason.proved, report))} />
          )}
          {stage.kind === "done" && (
            <>
              <ReceiptLines receipt={stage.receipt} />
              <button type="button" className="primary" onClick={merges > 0 ? plan : close}>
                {merges > 0 ? "Continue" : "Done"}
              </button>
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}
