import { useState } from "react";
import { contracts, hasFaucet, rpcHosts } from "../config";
import type { Session } from "../session";
import { ExplorerLink } from "./common";
import { ThemeIcon } from "./icons";
import { SecretDialog } from "./SecretDialog";

const THEME_KEY = "theme";
const GLOAM_URL = "https://github.com/gloamlabs/gloam-stellar";

const [firstHost, ...backupHosts] = rpcHosts;

export function toggleTheme(): void {
  const theme = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = theme;
  localStorage.setItem(THEME_KEY, theme);
}

export function Notices() {
  return (
    <>
      <p>
        <strong>Unaudited testnet prototype.</strong> Use test tokens only. Swaps hide who traded, not the assets, amounts or time. Stellar account signatures and
        consensus are not post-quantum.
      </p>
      <p>
        <strong>Who sees you connect.</strong> This page reads Stellar through {firstHost}
        {backupHosts.length > 0 && `, or through ${backupHosts.join(" or ")} when it does not answer`}. The server in use sees your IP address, the amounts you ask
        prices for, the Stellar accounts you deposit from or withdraw to, all your disposable accounts, and your signed deposits. The relayer sees your IP address and the spends you send it.{hasFaucet && " The faucet sees your IP address and the one-time code of the note it pays."}
      </p>
      <p>
        <a href={GLOAM_URL} target="_blank" rel="noreferrer noopener">
          Gloam
        </a>{" "}
        built the earlier post-quantum pool on Stellar testnet. Trades run on Soroswap.
      </p>
      <p className="row">
        <ExplorerLink kind="contract" id={contracts.pool}>
          Pool contract
        </ExplorerLink>
        <ExplorerLink kind="contract" id={contracts.verifier}>
          Verifier contract
        </ExplorerLink>
      </p>
    </>
  );
}

export function Settings({ session }: { session: Session }) {
  const [isSeedOpen, setIsSeedOpen] = useState(false);
  const [isKeyOpen, setIsKeyOpen] = useState(false);
  return (
    <div className="settings">
      <section className="sheet" aria-labelledby="settings-seed">
        <h2 id="settings-seed">Seed</h2>
        <p>Your seed restores the whole wallet. Anyone who has it can spend everything.</p>
        <button type="button" className="secondary" onClick={() => setIsSeedOpen(true)}>
          Show seed
        </button>
      </section>
      <section className="sheet" aria-labelledby="settings-public">
        <h2 id="settings-public">Public account</h2>
        <p>Your seed restores this account too. Export its key only to use it in another Stellar wallet.</p>
        <button type="button" className="secondary" onClick={() => setIsKeyOpen(true)}>
          Export key
        </button>
      </section>
      <section className="sheet" aria-labelledby="settings-theme">
        <h2 id="settings-theme">Appearance</h2>
        <button type="button" className="secondary" onClick={toggleTheme}>
          <ThemeIcon /> Switch between light and dark
        </button>
      </section>
      <section className="sheet" aria-labelledby="settings-network">
        <h2 id="settings-network">Network and privacy</h2>
        <Notices />
      </section>
      {isSeedOpen && (
        <SecretDialog
          title="Your seed"
          warning="Anyone who has this seed can spend everything."
          action="Show seed"
          reveal={(passphrase) => session.worker.call("revealSeed", passphrase)}
          onClose={() => setIsSeedOpen(false)}
        />
      )}
      {isKeyOpen && (
        <SecretDialog
          title="Key of your public account"
          warning="Anyone who has this key controls your public account. It opens nothing else of your wallet."
          action="Show key"
          reveal={(passphrase) => session.worker.call("revealPublicAccount", passphrase)}
          onClose={() => setIsKeyOpen(false)}
        />
      )}
    </div>
  );
}
