import { detailOf } from "../accounts/names";
import { describe } from "../../amount";
import { WALLET_NAME } from "../../chain/account";
import { assets, nativeAsset } from "../../config";
import { shorten } from "../../disclosure";
import { type Known, balanceText, isPresent } from "../accountStates";
import { Tile } from "../flow/Choices";
import { AccountsIcon, SealIcon, ShieldIcon } from "../icons";
import { type PageProps, availableOf } from "../pages/page";
import { type PublicFunds, fundsText } from "./publicFunds";
import { PRIVATE_SOURCE, PUBLIC_SOURCE } from "./source";

interface SourceStepProps {
  readonly snapshot: PageProps["snapshot"];
  readonly publicAccount: string;
  readonly funds: PublicFunds;
  readonly states: Readonly<Record<string, Known>>;
  readonly onChoose: (source: string) => void;
}

export function SourceStep({ snapshot, publicAccount, funds, states, onChoose }: SourceStepProps) {
  return (
    <section className="shield-sources" aria-labelledby="shield-sources-title">
      <h2 id="shield-sources-title">Move assets from</h2>
      <Tile
        icon={<ShieldIcon />}
        title="Public"
        detail={publicAccount ? `${WALLET_NAME} account ${shorten(publicAccount)}` : `Connect ${WALLET_NAME} in the next step`}
        value={publicAccount && <span className="shield-amounts">{assets.map(({ id }) => <span key={id}>{fundsText(funds[id], id)}</span>)}</span>}
        action="Shield"
        onChoose={() => onChoose(PUBLIC_SOURCE)}
      />
      <Tile
        icon={<SealIcon />}
        title="Private"
        detail="Your sealed balance"
        value={
          <span className="shield-amounts">
            {assets.map(({ id }) => (
              <span key={id}>{describe(availableOf(snapshot, id), id, false)}</span>
            ))}
          </span>
        }
        action="Unshield"
        onChoose={() => onChoose(PRIVATE_SOURCE)}
      />
      {snapshot.accounts.length > 0 && (
        <>
          <h3>Disposable accounts</h3>
          {[...snapshot.accounts].reverse().map(({ index, address }) => (
            <Tile
              key={address}
              icon={<AccountsIcon />}
              title={`Account ${index + 1}`}
              detail={<code>{shorten(address)}</code>}
              value={balanceText(states[address])}
              action={`Shield ${nativeAsset.code}`}
              isDisabled={!isPresent(states[address])}
              onChoose={() => onChoose(detailOf({ index, address }))}
            />
          ))}
        </>
      )}
    </section>
  );
}
