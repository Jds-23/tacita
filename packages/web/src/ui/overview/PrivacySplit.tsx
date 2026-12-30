import { nativeAsset } from "../../config";
import { ShieldIcon, UnshieldIcon } from "../icons";
import { hrefOf } from "../route";
import type { Show } from "./amounts";
import { type Holding, percentText, shareOf, sumOf, totalOf, valueOf } from "./holdings";
import type { Price } from "./usePrice";

const RADIUS = 42;
const CIRCUMFERENCE = 2 * Math.PI * RADIUS;

function Ring({ share }: { share: number | undefined }) {
  return (
    <div className="ring">
      <svg viewBox="0 0 100 100" aria-hidden="true" focusable="false">
        <circle cx="50" cy="50" r={RADIUS} className={share === undefined ? "ring-none" : "ring-public"} />
        {share !== undefined && share > 0 && (
          <circle cx="50" cy="50" r={RADIUS} className="ring-private" strokeDasharray={`${share * CIRCUMFERENCE} ${CIRCUMFERENCE}`} transform="rotate(-90 50 50)" />
        )}
      </svg>
      <p>
        <strong>{share === undefined ? "–" : percentText(share)}</strong>
        <span>private</span>
      </p>
    </div>
  );
}

export function PrivacySplit({ holdings, price, show }: { holdings: readonly Holding[]; price: Price; show: Show }) {
  const total = totalOf(holdings, price);
  const valueIn = (isPrivate: boolean): bigint | undefined =>
    sumOf(holdings.filter(({ place }) => (place === "private") === isPrivate).map((holding) => valueOf(holding, holdings, price)));
  const sealed = valueIn(true);
  const open = valueIn(false);
  const share = shareOf(sealed, total);
  const sides = [
    { name: "Public", detail: "Public account and disposable accounts", value: open, share: share === undefined ? undefined : 1 - share, page: "shield", action: "Shield", Icon: ShieldIcon },
    { name: "Private", detail: "Sealed balance", value: sealed, share, page: "unshield", action: "Unshield", Icon: UnshieldIcon },
  ] as const;
  return (
    <section className="card split" aria-labelledby="split-title">
      <h2 id="split-title" className="card-title">
        Privacy split
      </h2>
      <div className="split-body">
        <Ring share={share} />
        <ul>
          {sides.map(({ name, detail, value, share: part, page, action, Icon }) => (
            <li key={name} data-side={name}>
              <div>
                <strong>
                  {name}
                  {part !== undefined && ` ${percentText(part)}`}
                </strong>
                <span className="hint">{value === undefined ? detail : `${detail}, ${show(value, nativeAsset)} ${nativeAsset.code}`}</span>
              </div>
              <a className="button secondary" href={hrefOf(page)}>
                <Icon /> {action}
              </a>
            </li>
          ))}
        </ul>
      </div>
      {share === undefined && <p className="hint">{total === 0n ? "Nothing held yet." : "No split until every balance and price is read."}</p>}
    </section>
  );
}
