import { CopyButton, saveFile } from "../common";
import { Tint } from "../Tint";
import type { PageProps } from "./page";

export function Receive({ snapshot }: PageProps) {
  return (
    <section className="own-address sheet" aria-label="Your private address">
      <div className="identity">
        <div className="swatch">
          <Tint seed={snapshot.addressId} />
        </div>
        <p>
          Address ID <code>{snapshot.addressId}</code>
          <span className="hint">The person who pays you sees the same ID. Compare it over another channel.</span>
        </p>
      </div>
      <p>The address is long, so copy it or send it as a file.</p>
      <div className="row">
        <CopyButton text={snapshot.address}>Copy address</CopyButton>
        <button type="button" className="quiet" onClick={() => saveFile("private-address.txt", snapshot.address)}>
          Save as file
        </button>
      </div>
    </section>
  );
}
