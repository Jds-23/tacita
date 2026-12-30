import { useState } from "react";
import { assetById, assets, nativeAsset } from "../../config";
import { amountLabel, shorten } from "../../disclosure";
import { Problem } from "../common";
import { type Draft, draftProblem, emptyDraft, toIntent } from "../draft";
import { AmountCard, amountProblem } from "../flow/AmountCard";
import { Tile } from "../flow/Choices";
import { Flow, FlowBar } from "../flow/Flow";
import { type PageProps, availableOf } from "../pages/page";
import { goTo, hrefOf } from "../route";
import { AssetBar, AssetStep } from "./AssetStep";
import { useIsPrivateAddress } from "./privateAddress";
import { TILES } from "./source";
import { Side } from "./steps";

type UnshieldMoveProps = Pick<PageProps, "session" | "snapshot" | "publicAccount" | "onReview">;

export function UnshieldMove({ session, snapshot, publicAccount, onReview }: UnshieldMoveProps) {
  const [draft, setDraft] = useState<Draft>(() => emptyDraft("withdraw"));
  const [selected, setSelected] = useState<number>();
  const [isDetails, setIsDetails] = useState(false);
  const [problem, setProblem] = useState<string>();
  const asset = selected ?? assets[0]?.id ?? nativeAsset.id;
  const current: Draft = { ...draft, asset };
  const intent = toIntent(current);
  const available = availableOf(snapshot, asset);
  const payee = draft.payee.trim();
  const isPrivate = useIsPrivateAddress(session, payee);
  const change = (changes: Partial<Draft>): void => {
    setProblem(undefined);
    setDraft((previous) => ({ ...previous, ...changes }));
  };
  const missing = !isDetails
    ? selected === undefined
      ? "Select an asset"
      : undefined
    : isPrivate
      ? "Private address: use Send"
      : (amountProblem(draft.amount, asset, available, "Not enough sealed balance") ?? (payee ? undefined : "Enter a recipient"));
  const back = (): void => {
    if (isDetails) {
      setIsDetails(false);
      setProblem(undefined);
    } else goTo("unshield", TILES);
  };
  const submit = (): void => {
    if (missing) return setProblem(missing);
    if (!isDetails) return setIsDetails(true);
    const found = draftProblem(current, available, snapshot.addressId);
    setProblem(found);
    if (!found) onReview(intent);
  };
  return (
    <Flow
      label="Unshield"
      direction="Private → public"
      onBack={back}
      onSubmit={submit}
      bar={
        isDetails ? (
          <FlowBar action="Review" missing={missing} fee="Relayer fee, set at review" onCancel={() => goTo("overview")} />
        ) : (
          <AssetBar selected={selected} missing={missing} onClear={() => setSelected(undefined)} />
        )
      }
      side={
        <Side
          title="Unshield funds"
          position={isDetails ? 2 : 1}
          intent={intent}
          snapshot={snapshot}
          rows={[
            { label: "Route", value: "Private → public" },
            { label: "Source", value: "Your sealed balance" },
            { label: "Destination", value: payee ? shorten(payee) : "Not set" },
            { label: "Asset", value: selected === undefined ? "Not set" : assetById(asset).code },
            { label: "Amount", value: intent.units > 0n ? amountLabel(intent.units, asset) : "Not set" },
            { label: "Proof", value: "Made on this device" },
          ]}
          note="Making the proof takes time. Keep this page open."
        />
      }
    >
      {isDetails ? (
        <>
          <p className="unshield-strip">
            <strong>Unshielding makes these funds public.</strong>
          </p>
          <label>
            To Stellar account
            <input className="mono" spellCheck={false} autoComplete="off" placeholder="G… or C…" value={draft.payee} onChange={({ target }) => change({ payee: target.value })} />
          </label>
          {isPrivate && (
            <p className="hint" role="status">
              This is a private address. Unshield pays only public Stellar accounts. <a href={hrefOf("send")}>Pay it privately with Send</a>, and paste the address there.
            </p>
          )}
          {(asset === nativeAsset.id || publicAccount !== snapshot.publicAddress) && (
            <Tile title="To my public account" detail={<code>{shorten(publicAccount)}</code>} isSelected={payee === publicAccount} onChoose={() => change({ payee: publicAccount })} />
          )}
          <AmountCard label="You unshield" asset={asset} amount={draft.amount} available={available} balanceLabel="sealed" onAmount={(amount) => change({ amount })} />
          <p className="hint">The relayer fee is taken out of this amount, so the recipient gets less. The fee is shown when you review.</p>
        </>
      ) : (
        <AssetStep selected={selected} balanceOf={(id) => availableOf(snapshot, id)} onSelect={setSelected} />
      )}
      {problem && <Problem>{problem}</Problem>}
    </Flow>
  );
}
