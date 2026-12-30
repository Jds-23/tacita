import type { ReactNode } from "react";
import { assetById } from "../../config";
import { AssetChoice } from "../flow/Choices";
import { FlowBar } from "../flow/Flow";

interface AssetStepProps {
  readonly selected: number | undefined;
  readonly balanceOf: (asset: number) => bigint | undefined;
  readonly onSelect: (asset: number | undefined) => void;
  readonly children?: ReactNode;
}

export function AssetStep({ selected, balanceOf, onSelect, children }: AssetStepProps) {
  return (
    <>
      {children}
      <AssetChoice selected={selected} balanceOf={balanceOf} onSelect={onSelect} />
    </>
  );
}

export function AssetBar({ selected, missing, onClear }: { selected: number | undefined; missing: string | undefined; onClear: () => void }) {
  return (
    <FlowBar
      action="Continue"
      missing={missing}
      note={
        selected !== undefined && (
          <p className="shield-selected">
            <span>1 asset selected: {assetById(selected).code}</span>
            <button type="button" className="text-button" onClick={onClear}>
              Clear
            </button>
          </p>
        )
      }
    />
  );
}
