import { ChevronIcon } from "../icons";
import { type Page, hrefOf } from "../route";
import { type Show, notCurrentText } from "./amounts";
import { Bar } from "./Bar";
import { type Holding, type Place, percentText, shareOf, totalOf, valueOf } from "./holdings";
import type { Price } from "./usePrice";

const OPENS: Readonly<Record<Place, { page: Page; label: string }>> = {
  private: { page: "send", label: "Send" },
  public: { page: "shield", label: "Shield" },
  disposable: { page: "accounts", label: "Accounts" },
};

const WHERE: Readonly<Record<Place, string>> = {
  private: "Sealed balance",
  public: "Public account",
  disposable: "Disposable accounts",
};

interface AssetsTableProps {
  readonly holdings: readonly Holding[];
  readonly price: Price;
  readonly show: Show;
  readonly isCurrent: boolean;
  readonly ledger: number;
  readonly reservedUntil: number | undefined;
}

export function AssetsTable({ holdings, price, show, isCurrent, ledger, reservedUntil }: AssetsTableProps) {
  const total = totalOf(holdings, price);
  const rows = [...holdings].sort((left, right) => left.asset.id - right.asset.id);
  return (
    <section className="card assets" aria-labelledby="assets-title">
      <h2 id="assets-title" className="card-title">
        Assets
      </h2>
      <table>
        <thead>
          <tr>
            <th scope="col">Asset</th>
            <th scope="col">Visibility</th>
            <th scope="col">Balance</th>
            <th scope="col">Share</th>
            <th scope="col">
              <span className="visually-hidden">Open</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((holding) => {
            const { asset, place, units, pending, note } = holding;
            const share = shareOf(valueOf(holding, holdings, price), total);
            const { page, label } = OPENS[place];
            const isSealed = place === "private";
            return (
              <tr key={`${asset.id}/${place}`}>
                <th scope="row">
                  <span className="asset-name">{asset.code}</span>
                  <span className="hint">{WHERE[place]}</span>
                </th>
                <td>
                  <span className="visibility" data-private={isSealed}>
                    {isSealed ? "Private" : "Public"}
                  </span>
                </td>
                <td className="asset-balance" data-current={!isSealed || isCurrent}>
                  <strong data-balance={isSealed && typeof units === "bigint" ? asset.code : undefined}>{show(units, asset)}</strong>
                  {isSealed && !isCurrent && <span className="hint">{notCurrentText(ledger)}</span>}
                  {pending > 0n && (
                    <span className="hint">
                      {show(pending, asset)} waiting until ledger {reservedUntil}
                    </span>
                  )}
                  {note && <span className="hint">{note}</span>}
                </td>
                <td className="asset-share">
                  {share === undefined ? (
                    <span className="hint">–</span>
                  ) : (
                    <>
                      <Bar share={share} />
                      <span>{percentText(share)}</span>
                    </>
                  )}
                </td>
                <td className="asset-open">
                  <a href={hrefOf(page)} aria-label={`${label}, ${asset.code}`} title={label}>
                    <ChevronIcon />
                  </a>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
