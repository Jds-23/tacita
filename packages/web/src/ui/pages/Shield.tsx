import "../../styles/shield.css";
import { hasFaucet, nativeAsset } from "../../config";
import { disclose } from "../../disclosure";
import { useAccountStates } from "../accountStates";
import { Envelope } from "../Envelope";
import { Faucet } from "../Faucet";
import { Flow, Summary } from "../flow/Flow";
import { goTo } from "../route";
import { usePublicFunds } from "../shield/publicFunds";
import { ShieldMove } from "../shield/ShieldMove";
import { SourceStep } from "../shield/SourceStep";
import { PRIVATE_SOURCE, TILES, shieldIntent, sourceOf } from "../shield/source";
import { STEPS } from "../shield/steps";
import { UnshieldMove } from "../shield/UnshieldMove";
import { type PageProps, isEmptyWallet } from "./page";

export type Direction = "shield" | "unshield";

export function Shield({ direction, ...props }: PageProps & { direction: Direction }) {
  const { snapshot, detail, publicAccount, onReview } = props;
  const funds = usePublicFunds(publicAccount, snapshot.ledger);
  const states = useAccountStates(snapshot.accounts, snapshot.ledger);
  const named = sourceOf(detail, snapshot.accounts);
  if (direction === "unshield" && detail !== TILES) return <UnshieldMove {...props} />;
  if (direction === "shield" && named && named.kind !== "private") {
    return <ShieldMove {...props} key={detail} source={named} funds={funds} state={named.kind === "disposable" ? states[named.account.address] : undefined} />;
  }
  const choose = (source: string): void => (source === PRIVATE_SOURCE ? goTo("unshield") : goTo("shield", source));
  const isFirst = isEmptyWallet(snapshot);
  const faucet = hasFaucet && direction === "shield" && <Faucet isFirst={isFirst} request={snapshot.faucetRequest} onStart={onReview} />;
  return (
    <Flow
      label={direction === "shield" ? "Shield" : "Unshield"}
      onSubmit={() => undefined}
      bar={<p className="hint">Choose where the money comes from.</p>}
      side={
        <>
          <Summary title="Shield or unshield" status="Draft" steps={STEPS} position={0} rows={[{ label: "Source", value: "Not set" }]} />
          {direction === "shield" && <Envelope disclosure={disclose(shieldIntent({ kind: "public" }, nativeAsset.id, 0n, publicAccount), 0, undefined, snapshot.publicAddress)} seed={snapshot.addressId} />}
        </>
      }
    >
      {isFirst && faucet}
      <SourceStep snapshot={snapshot} publicAccount={publicAccount} funds={funds} states={states} onChoose={choose} />
      {!isFirst && faucet && <div className="shield-faucet">{faucet}</div>}
    </Flow>
  );
}
