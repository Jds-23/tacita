import "../../styles/receive.css";
import { nativeAsset } from "../../config";
import { shorten } from "../../disclosure";
import { PublicChoice, publicName } from "../AccountPicker";
import { CopyButton, ExplorerLink, saveFile } from "../common";
import { Flow, Summary } from "../flow/Flow";
import { QrCode } from "../receive/QrCode";
import { goTo } from "../route";
import { Tint } from "../Tint";
import type { PageProps } from "./page";

const PUBLIC = "public";
const SIDES = [
  { detail: "", label: "Private" },
  { detail: PUBLIC, label: "Public" },
] as const;
const STEPS = ["Copy the address or save it as a file", "Give it to the person who pays you", "Wait for the money to arrive"] as const;

export function Receive({ snapshot, detail, publicAccount, onPublicAccount }: PageProps) {
  const isPublic = detail === PUBLIC;
  const address = isPublic ? publicAccount : snapshot.address;
  return (
    <Flow
      label="Receive"
      onSubmit={() => undefined}
      bar={
        <div className="receive-actions">
          <CopyButton text={address}>Copy address</CopyButton>
          <button type="button" className="secondary" onClick={() => saveFile(isPublic ? "public-address.txt" : "private-address.txt", address)}>
            Save as file
          </button>
        </div>
      }
      side={
        <Summary
          title="Share your address"
          status="Ready"
          steps={STEPS}
          position={0}
          rows={[
            { label: "Receiving into", value: isPublic ? "Your public account" : "Your sealed balance" },
            { label: "Copy gives", value: isPublic ? "A public Stellar address" : "Your full private address" },
            { label: "Network", value: "Stellar testnet" },
            { label: "Funds arrive", value: isPublic ? "In public. Shield them to seal them" : "Private, when the transfer is in the pool" },
          ]}
          note={isPublic ? "Everyone can see what arrives at a public address and what it holds." : "Only someone with access to the same pool can pay a private address."}
        />
      }
    >
      <div className="receive-switch" role="group" aria-label="Kind of address">
        {SIDES.map((side) => (
          <button key={side.label} type="button" aria-pressed={(side.detail === PUBLIC) === isPublic} onClick={() => goTo("receive", side.detail)}>
            {side.label}
          </button>
        ))}
      </div>
      {isPublic ? (
        <section className="receive-card" aria-label="Your public address">
          <h2>Your public address</h2>
          <p className="receive-warning">This address is public. Anyone can see who pays it and how much.</p>
          <QrCode text={publicAccount} label={`QR code of your public address ${shorten(publicAccount)}`} />
          <code className="receive-address">{publicAccount}</code>
          <ExplorerLink kind="account" id={publicAccount}>
            Open on the explorer
          </ExplorerLink>
          <p className="hint">
            {publicName(publicAccount, snapshot.publicAddress)}.{publicAccount === snapshot.publicAddress && ` It can receive ${nativeAsset.code} only. The first payment must be at least 1 ${nativeAsset.code}, which creates the account.`}
          </p>
          <PublicChoice account={publicAccount} builtIn={snapshot.publicAddress} onAccount={onPublicAccount} />
        </section>
      ) : (
        <section className="receive-card" aria-label="Your private address">
          <h2>Your private address</h2>
          <div className="identity">
            <div className="swatch">
              <Tint seed={snapshot.addressId} />
            </div>
            <p>
              Address ID <code>{snapshot.addressId}</code>
              <span className="hint">The person who pays you sees the same ID. Compare it over another channel.</span>
            </p>
          </div>
          <p>The address is too long for a QR code that scans well, so copy it or send it as a file.</p>
        </section>
      )}
    </Flow>
  );
}
