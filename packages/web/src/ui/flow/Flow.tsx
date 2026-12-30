import type { FormEvent, ReactNode } from "react";
import "../../styles/flow.css";
import { BackIcon, CheckIcon } from "../icons";

interface FlowProps {
  readonly label: string;
  readonly direction?: string;
  readonly onBack?: (() => void) | undefined;
  readonly onSubmit: () => void;
  readonly bar: ReactNode;
  readonly side: ReactNode;
  readonly children: ReactNode;
}

export function Flow({ label, direction, onBack, onSubmit, bar, side, children }: FlowProps) {
  const submit = (event: FormEvent): void => {
    event.preventDefault();
    onSubmit();
  };
  return (
    <div className="flow">
      <form className="flow-work" aria-label={label} onSubmit={submit} noValidate>
        {(onBack || direction) && (
          <div className="flow-head">
            {onBack && (
              <button type="button" className="icon-button" onClick={onBack} aria-label="Back">
                <BackIcon />
              </button>
            )}
            {direction && <span className="flow-direction">{direction}</span>}
          </div>
        )}
        <div className="flow-body">{children}</div>
        <div className="flow-bar">{bar}</div>
      </form>
      <aside className="flow-side" aria-label="Summary">
        {side}
      </aside>
    </div>
  );
}

interface FlowBarProps {
  readonly action: string;
  readonly missing?: string | undefined;
  readonly fee?: string | undefined;
  readonly note?: ReactNode;
  readonly onCancel?: (() => void) | undefined;
}

export function FlowBar({ action, missing, fee, note, onCancel }: FlowBarProps) {
  return (
    <>
      {fee && (
        <p className="flow-fee">
          <span>Fee</span> <span>{fee}</span>
        </p>
      )}
      {note && <div className="flow-note">{note}</div>}
      <div className="flow-buttons">
        {onCancel && (
          <button type="button" className="secondary" onClick={onCancel}>
            Cancel
          </button>
        )}
        <button type="submit" className="primary" disabled={missing !== undefined}>
          {missing ?? action}
        </button>
      </div>
    </>
  );
}

export interface SummaryRow {
  readonly label: string;
  readonly value: ReactNode;
}

interface SummaryProps {
  readonly title: string;
  readonly status: string;
  readonly steps?: readonly string[];
  readonly position?: number;
  readonly rows: readonly SummaryRow[];
  readonly note?: ReactNode;
  readonly children?: ReactNode;
}

const stepState = (index: number, position: number): string => (index < position ? "done" : index === position ? "now" : "next");

export function Summary({ title, status, steps = [], position = 0, rows, note, children }: SummaryProps) {
  return (
    <section className="summary sheet" aria-label={title}>
      <header className="summary-head">
        <h2>{title}</h2>
        <span className="pill">{status}</span>
      </header>
      {steps.length > 0 && (
        <ol className="summary-steps">
          {steps.map((step, index) => (
            <li key={step} data-state={stepState(index, position)} aria-current={index === position ? "step" : undefined}>
              <span className="summary-mark">{index < position ? <CheckIcon /> : index + 1}</span>
              {step}
            </li>
          ))}
        </ol>
      )}
      <dl className="summary-rows">
        {rows.map(({ label, value }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {note && <p className="hint">{note}</p>}
      {children}
    </section>
  );
}
