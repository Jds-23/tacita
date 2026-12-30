import type { ReactNode } from "react";
import { describe } from "../../amount";
import { type Asset, assets } from "../../config";
import { ChevronIcon } from "../icons";

interface TileProps {
  readonly title: ReactNode;
  readonly detail?: ReactNode;
  readonly value?: ReactNode;
  readonly action?: string;
  readonly icon?: ReactNode;
  readonly isSelected?: boolean;
  readonly isDisabled?: boolean;
  readonly onChoose: () => void;
}

export function Tile({ title, detail, value, action, icon, isSelected, isDisabled = false, onChoose }: TileProps) {
  return (
    <button type="button" className="tile" aria-pressed={isSelected} disabled={isDisabled} onClick={onChoose}>
      {icon}
      <span className="tile-text">
        <strong>{title}</strong>
        {detail && <span className="hint">{detail}</span>}
      </span>
      {value && <span className="tile-value">{value}</span>}
      {action && (
        <span className="tile-action">
          {action} <ChevronIcon />
        </span>
      )}
    </button>
  );
}

export function AssetMark({ asset }: { asset: Asset }) {
  return (
    <span className="asset-mark" aria-hidden="true">
      {asset.code.slice(0, 1)}
    </span>
  );
}

interface AssetChoiceProps {
  readonly selected: number | undefined;
  readonly balanceOf: (asset: number) => bigint | undefined;
  readonly onSelect: (asset: number) => void;
}

export function AssetChoice({ selected, balanceOf, onSelect }: AssetChoiceProps) {
  return (
    <fieldset className="asset-choice">
      <legend>Select asset</legend>
      {assets.map((asset) => {
        const units = balanceOf(asset.id);
        return (
          <label key={asset.id}>
            <input type="radio" name="asset" checked={selected === asset.id} onChange={() => onSelect(asset.id)} />
            <AssetMark asset={asset} />
            <strong>{asset.code}</strong>
            <span className="tile-value">{units === undefined ? "Not read yet" : describe(units, asset.id, false)}</span>
          </label>
        );
      })}
    </fieldset>
  );
}
