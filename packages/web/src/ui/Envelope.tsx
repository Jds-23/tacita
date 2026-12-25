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
  readonly level?: "h2" | "h3";
}

export function Envelope({ disclosure, seed, stamp, level: Heading = "h2" }: EnvelopeProps) {
  return (
    <section className="envelope" aria-label="What is public and what stays hidden">
      <Tint {...(seed ? { seed } : {})} />
      <Heading className="envelope-headline">{disclosure.headline}</Heading>
      <div className="window">
        <h4>
          <EyeIcon /> Everyone can see
        </h4>
        <Facts facts={disclosure.visible} />
      </div>
      <div className="sealed">
        <h4>
          <SealIcon /> Stays hidden
        </h4>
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
