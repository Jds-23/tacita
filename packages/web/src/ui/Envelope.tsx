import type { ReactNode } from "react";
import { type Disclosure, type Fact, SERVICE_NOTICE } from "../disclosure";
import { EyeIcon, SealIcon } from "./icons";
import { Tint } from "./Tint";

function Facts({ facts }: { facts: readonly Fact[] }) {
  return (
    <dl className="facts">
      {facts.map(({ label, value }) => (
        <div key={label}>
          <dt>{label}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

interface EnvelopeProps {
  readonly disclosure: Disclosure;
  readonly seed?: string | undefined;
  readonly stamp?: ReactNode;
}

export function Envelope({ disclosure, seed, stamp }: EnvelopeProps) {
  return (
    <section className="envelope" aria-label="What is public and what stays hidden">
      <Tint {...(seed ? { seed } : {})} />
      <h2 className="envelope-headline">{disclosure.headline}</h2>
      <div className="window">
        <h3>
          <EyeIcon /> Everyone can see
        </h3>
        <Facts facts={disclosure.visible} />
      </div>
      <div className="sealed">
        <h3>
          <SealIcon /> Stays hidden
        </h3>
        <Facts facts={disclosure.hidden} />
      </div>
      {stamp}
      <div className="envelope-notes">
        {disclosure.caution && <p>{disclosure.caution}</p>}
        <p>{SERVICE_NOTICE}</p>
      </div>
    </section>
  );
}

export function Postmark({ ledger }: { ledger: number }) {
  return (
    <div className="postmark" role="img" aria-label={`Included in ledger ${ledger}`}>
      <span>Stellar testnet</span>
      <strong>{ledger}</strong>
      <span>ledger</span>
    </div>
  );
}
