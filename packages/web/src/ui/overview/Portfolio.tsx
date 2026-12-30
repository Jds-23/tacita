import { WALLET_NAME } from "../../chain/account";
import { assets, nativeAsset } from "../../config";
import type { Snapshot } from "../../wallet/protocol";
import { type Show, notCurrentText } from "./amounts";
import { Bar } from "./Bar";
import { ConnectVarial } from "../ConnectVarial";
import { type Holding, PLACE_NAMES, type Place, pricedAsset, shareOf, sumOf, totalOf, unitsOfAsset, valueOf } from "./holdings";
import type { Price } from "./usePrice";

interface PortfolioProps {
  readonly holdings: readonly Holding[];
  readonly price: Price;
  readonly snapshot: Snapshot;
  readonly isCurrent: boolean;
  readonly publicAccount: string;
  readonly show: Show;
  readonly onPublicAccount: (address: string) => void;
}

const PLACES: readonly Place[] = ["public", "private", "disposable"];

function gapsOf(holdings: readonly Holding[], price: Price): string[] {
  const gaps = holdings
    .filter(({ units }) => typeof units !== "bigint")
    .map(({ place, asset, units }) => `${asset.code}, ${PLACE_NAMES[place].toLowerCase()}: ${units === "reading" ? "still being read" : units === "failed" ? "could not be read" : "not read yet"}.`);
  if (price.kind === "failed") gaps.push(`No ${pricedAsset.code} price. ${price.message}`);
  if (price.kind === "reading" && unitsOfAsset(holdings, pricedAsset) !== 0n) gaps.push(`The ${pricedAsset.code} price is still being read.`);
  return gaps;
}

function Total({ holdings, price, snapshot, isCurrent, publicAccount, show }: PortfolioProps) {
  const total = totalOf(holdings, price);
  const waiting = holdings.filter(({ pending }) => pending > 0n);
  const held = unitsOfAsset(holdings, pricedAsset);
  return (
    <div className="portfolio-total" data-current={isCurrent}>
      <h2 className="card-title">Portfolio</h2>
      {total !== undefined ? (
        <p className="total">
          <strong>{show(total, nativeAsset)}</strong> {nativeAsset.code}
        </p>
      ) : (
        <>
          <p className="hint">No total. Tokens shown apart.</p>
          <ul className="apart">
            {assets.map((asset) => (
              <li key={asset.id}>
                <strong>{show(unitsOfAsset(holdings, asset), asset)}</strong> {asset.code}
              </li>
            ))}
          </ul>
          <ul className="hint" aria-label="What is missing">
            {gapsOf(holdings, price).map((gap) => (
              <li key={gap}>{gap}</li>
            ))}
          </ul>
        </>
      )}
      {!isCurrent && <p className="hint">{notCurrentText(snapshot.ledger)}</p>}
      {total !== undefined && typeof held === "bigint" && held > 0n && (
        <p className="hint">Estimate: {pricedAsset.code} at the swap price of 1 {pricedAsset.code}, without price impact.</p>
      )}
      <p className="hint">{publicAccount ? "Private, public account and disposable accounts." : "Private and disposable accounts. No public account is connected."} Disposable accounts count XLM only.</p>
      {waiting.length > 0 && (
        <p className="hint">
          Not counted, waiting until ledger {snapshot.reservedUntil}: {waiting.map(({ asset, pending }) => `${show(pending, asset)} ${asset.code}`).join(", ")}.
        </p>
      )}
    </div>
  );
}

function Cell({ place, ...props }: PortfolioProps & { place: Place }) {
  const { holdings, price, snapshot, isCurrent, publicAccount, show, onPublicAccount } = props;
  const own = holdings.filter((holding) => holding.place === place);
  const share = shareOf(sumOf(own.map((holding) => valueOf(holding, price))), totalOf(holdings, price));
  const count = snapshot.accounts.length;
  const isDisconnected = place === "public" && !publicAccount;
  return (
    <div className="portfolio-cell" data-place={place}>
      <h3 className="card-title">{PLACE_NAMES[place]}</h3>
      {isDisconnected ? (
        <>
          <p className="hint">Not connected.</p>
          <ConnectVarial label={`Connect ${WALLET_NAME}`} className="secondary" onConnected={onPublicAccount} />
        </>
      ) : (
        <>
          <ul className="cell-amounts">
            {own.map(({ asset, units, note }) => (
              <li key={asset.id}>
                <strong>{show(units, asset)}</strong> {asset.code}
                {note && <span className="hint"> {note}</span>}
              </li>
            ))}
          </ul>
          {place === "disposable" && (
            <p className="hint">
              {count} {count === 1 ? "account" : "accounts"}
            </p>
          )}
          {place === "private" && !isCurrent && <p className="hint">{notCurrentText(snapshot.ledger)}</p>}
          {share !== undefined && <Bar share={share} />}
        </>
      )}
    </div>
  );
}

export function Portfolio(props: PortfolioProps) {
  return (
    <section className="portfolio" aria-label="Portfolio">
      <Total {...props} />
      {PLACES.map((place) => (
        <Cell key={place} place={place} {...props} />
      ))}
    </section>
  );
}
