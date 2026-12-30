import { useState } from "react";
import { WALLET_NAME } from "../../chain/account";
import { assetById, assets, nativeAsset } from "../../config";
import { amountLabel, shorten } from "../../disclosure";
import { type Known, isPresent, spendable } from "../accountStates";
import { Problem } from "../common";
import { AmountCard, amountProblem, unitsOf } from "../flow/AmountCard";
import { Flow, FlowBar } from "../flow/Flow";
import { AccountPicker } from "../AccountPicker";
import type { PageProps } from "../pages/page";
import { goTo } from "../route";
import { AssetBar, AssetStep } from "./AssetStep";
import { type PublicFunds, heldOf, movableOf } from "./publicFunds";
import { type ShieldSource, TILES, shieldIntent } from "./source";
import { Side } from "./steps";

type ShieldMoveProps = Pick<PageProps, "snapshot" | "publicAccount" | "onPublicAccount" | "onReview"> & {
  readonly source: ShieldSource;
  readonly funds: PublicFunds;
  readonly state: Known;
};

export function ShieldMove({ source, funds, state, snapshot, publicAccount, onPublicAccount, onReview }: ShieldMoveProps) {
  const isPublic = source.kind === "public";
  const [selected, setSelected] = useState<number | undefined>(isPublic ? undefined : nativeAsset.id);
  const [isDetails, setIsDetails] = useState(!isPublic);
  const [amount, setAmount] = useState("");
  const [problem, setProblem] = useState<string>();
  const asset = selected ?? assets[0]?.id ?? nativeAsset.id;
  const token = assetById(asset);
  const own = isPublic ? funds[asset] : state;
  const held = heldOf(own);
  const movable = isPublic ? movableOf(own, asset) : spendable(own);
  const intent = shieldIntent(source, asset, unitsOf(amount, asset), publicAccount);
  const from = source.kind === "public" ? (publicAccount ? `${WALLET_NAME} ${shorten(publicAccount)}` : "Not connected") : `Account ${source.account.index + 1} (${shorten(source.account.address)})`;
  const missing =
    isPublic && !publicAccount
      ? `Connect ${WALLET_NAME}`
      : !isDetails
        ? selected === undefined
          ? "Select an asset"
          : undefined
        : !isPublic && !isPresent(state)
        ? state === "missing"
          ? "Account not funded yet"
          : "Account balance not read"
        : amountProblem(amount, asset, held, isPublic ? "The connected account does not hold this amount" : "This account does not hold this amount");

  const back = (): void => {
    if (isPublic && isDetails) {
      setIsDetails(false);
      setProblem(undefined);
    } else goTo("shield", TILES);
  };
  const submit = (): void => {
    if (missing) return setProblem(missing);
    if (!isDetails) return setIsDetails(true);
    onReview(intent);
  };
  const picker = isPublic && (
    <AccountPicker
      account={publicAccount}
      onAccount={(account) => {
        setProblem(undefined);
        onPublicAccount(account);
      }}
    />
  );

  return (
    <Flow
      label="Shield"
      direction="Public → private"
      onBack={back}
      onSubmit={submit}
      bar={
        isDetails ? (
          <FlowBar action="Review" missing={missing} fee="Network fee, shown at review" onCancel={() => goTo("overview")} />
        ) : (
          <AssetBar selected={selected} missing={missing} onClear={() => setSelected(undefined)} />
        )
      }
      side={
        <Side
          title="Shield funds"
          position={isDetails ? 2 : 1}
          intent={intent}
          snapshot={snapshot}
          rows={[
            { label: "Route", value: "Public → private" },
            { label: "Source", value: from },
            { label: "Destination", value: "Your sealed balance" },
            { label: "Asset", value: selected === undefined ? "Not set" : token.code },
            { label: "Amount", value: intent.units > 0n ? amountLabel(intent.units, asset) : "Not set" },
            { label: "Signed by", value: isPublic ? `You, in ${WALLET_NAME}` : "The account's key, on this device" },
          ]}
          note="Keep this page open until the deposit is in the pool."
        />
      }
    >
      {isDetails ? (
        <>
          {picker}
          <AmountCard
            label={isPublic ? "You deposit" : "You shield"}
            asset={asset}
            amount={amount}
            available={movable}
            balanceLabel={isPublic ? "can go in" : "can go back"}
            onAmount={(next) => {
              setProblem(undefined);
              setAmount(next);
            }}
          />
          <p className="hint">
            {isPublic
              ? asset === nativeAsset.id
                ? "MAX leaves the reserve Stellar locks in the account, and a little for the network fee."
                : "The network fee is paid in XLM."
              : "The reserve of about 1 XLM stays in the account. Money inside other apps must be taken out there first."}
          </p>
        </>
      ) : (
        <AssetStep selected={selected} balanceOf={(id) => heldOf(funds[id])} onSelect={setSelected}>
          {picker}
          {publicAccount && assets.some(({ id }) => funds[id] === "missing") && <p className="hint">A token without a balance here is not held by this account yet.</p>}
        </AssetStep>
      )}
      {problem && <Problem>{problem}</Problem>}
    </Flow>
  );
}
