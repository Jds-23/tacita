import type { ReactNode } from "react";
import { readable } from "./parts";
import type { Asker as AskerFacts, OpenRequest, Trust } from "./source";

const LABELS = { idle: "Linked app", connect: "Connect request", transaction: "Signing request", authEntry: "Signing request" } as const;
const CONFIRMED_LABELS = { idle: "Linked to", connect: "Connect request from", transaction: "Signing request from", authEntry: "Signing request from" } as const;

const WARNINGS = {
  unverified: "WalletConnect could not confirm this.",
  mismatch: "WalletConnect saw this request come from another address. This app can be a fake.",
  scam: "WalletConnect lists this app as a scam. You can only decline.",
} as const satisfies Partial<Record<Trust, string>>;

function ClaimedName({ name }: { name: string }) {
  return <bdi className="connect-claimed">{readable(name)}</bdi>;
}

function Panel({ trust, label, children }: { trust: Trust; label: string; children: ReactNode }) {
  return (
    <div className="connect-asker" role="group" aria-label="Requesting site" data-trust={trust}>
      <span>{label}</span>
      {children}
    </div>
  );
}

export function Asker({ asker: { origin, name, trust }, open }: { asker: AskerFacts; open: OpenRequest | undefined }) {
  const stage = open?.request.kind ?? "idle";
  const site = <strong data-origin={origin}>{readable(origin)}</strong>;
  if (trust === "checked" || trust === "verified") {
    return (
      <Panel trust={trust} label={CONFIRMED_LABELS[stage]}>
        {site}
        {trust === "verified" && <p>WalletConnect signed that this link came from this address. Continue only if you copied the link there yourself.</p>}
        {name !== undefined && (
          <p>
            The app calls itself <ClaimedName name={name} />
          </p>
        )}
      </Panel>
    );
  }
  return (
    <Panel trust={trust} label={LABELS[stage]}>
      <p>
        Says it is {name !== undefined && <><ClaimedName name={name} />, </>}
        {site}.
      </p>
      <p className="connect-warning">{WARNINGS[trust]}</p>
    </Panel>
  );
}
