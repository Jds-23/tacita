import { type ReactNode, useEffect, useRef, useState } from "react";
import "../../styles/send.css";
import { describe } from "../../amount";
import { assetById, assets } from "../../config";
import { type Disclosure, disclose, shorten } from "../../disclosure";
import { Problem } from "../common";
import { type Draft, draftProblem, emptyDraft, toIntent } from "../draft";
import { Envelope } from "../Envelope";
import { AmountCard, amountProblem, unitsOf } from "../flow/AmountCard";
import { AssetChoice } from "../flow/Choices";
import { Flow, FlowBar, Summary, type SummaryRow } from "../flow/Flow";
import { goTo, hrefOf } from "../route";
import { type Recipient, useRecipient } from "../send/recipient";
import { RecipientField } from "../send/RecipientField";
import { type PageProps, availableOf, pendingOf } from "./page";

const STEPS = ["Select asset", "Enter recipient and amount", "Review and confirm"] as const;
const ASSET_STEP = 0;
const DETAILS_STEP = 1;
const NOT_SET = "Not set";
const NOT_READ = "Balance not read yet";
const SHORTAGE = "More than your sealed balance";
const FIRST_FIELD = "input:checked, textarea";

interface Mode {
  readonly status: string;
  readonly action: string;
  readonly route: string;
  readonly visibility: string;
  readonly fee: string | undefined;
}

const UNDECIDED: Mode = { status: "Draft", action: "Review payment", route: "Set by the address", visibility: "Set by the address", fee: undefined };
const PRIVATE: Mode = {
  status: "Private",
  action: "Review private payment",
  route: "Private transfer",
  visibility: "Private: sender, recipient, asset and amount stay hidden",
  fee: "None",
};
const PUBLIC: Mode = {
  status: "Public",
  action: "Review public payment",
  route: "Private balance to public account",
  visibility: "Public: everyone can see the recipient, asset and amount",
  fee: "Set when you review, taken out of the amount",
};

function modeOf({ kind }: Recipient): Mode {
  if (kind === "private") return PRIVATE;
  return kind === "public" ? PUBLIC : UNDECIDED;
}

function recipientText(recipient: Recipient): string {
  switch (recipient.kind) {
    case "empty":
      return NOT_SET;
    case "checking":
      return "Checking the address";
    case "private":
      return `ID ${shorten(recipient.id)}`;
    case "public":
      return shorten(recipient.address);
    case "own":
      return "Your own address";
    case "invalid":
      return "Not a usable address";
  }
}

function recipientProblem(recipient: Recipient): string | undefined {
  switch (recipient.kind) {
    case "empty":
      return "Enter a recipient";
    case "checking":
      return "Checking the address";
    case "own":
      return "Enter another recipient";
    case "invalid":
      return "Correct the recipient";
    case "private":
    case "public":
      return undefined;
  }
}

function draftOf(asset: number, amount: string, recipient: Recipient, memo: string): Draft {
  if (recipient.kind === "public") return { ...emptyDraft("withdraw"), asset, amount, payee: recipient.address };
  const draft = { ...emptyDraft("transfer"), asset, amount, memo };
  return recipient.kind === "private" ? { ...draft, recipient: recipient.address, recipientId: recipient.id } : draft;
}

interface MemoProps {
  readonly memo: string;
  readonly recipient: Recipient;
  readonly onMemo: (memo: string) => void;
}

function Memo({ memo, recipient, onMemo }: MemoProps) {
  if (recipient.kind === "public") {
    if (!memo) return <p className="hint">A public payment from here cannot carry a memo. Do not pay an account that needs one.</p>;
    return (
      <div className="stack send-memo">
        <Problem>A public payment cannot carry your memo “{memo}”. Remove it to continue, or enter a private address.</Problem>
        <button type="button" className="secondary" onClick={() => onMemo("")}>
          Remove memo
        </button>
      </div>
    );
  }
  if (recipient.kind !== "private" && !memo) return undefined;
  return (
    <label>
      Memo, only the recipient can read it
      <input value={memo} autoComplete="off" onChange={({ target }) => onMemo(target.value)} />
    </label>
  );
}

function Side({ position, rows, status, disclosure, seed }: { position: number; rows: readonly SummaryRow[]; status: string; disclosure: Disclosure | undefined; seed: string }): ReactNode {
  return (
    <>
      <Summary title="Build the payment" status={status} steps={STEPS} position={position} rows={rows} note="Nothing is sent until you confirm in the review.">
        <a href={hrefOf("activity")}>View activity</a>
      </Summary>
      {disclosure && <Envelope disclosure={disclosure} seed={seed} />}
    </>
  );
}

export function Send({ session, snapshot, onReview }: PageProps) {
  const isRead = snapshot.ledger > 0;
  const balanceOf = (id: number): bigint | undefined => (isRead ? availableOf(snapshot, id) : undefined);
  const [chosen, setChosen] = useState<number>();
  const [step, setStep] = useState(ASSET_STEP);
  const [amount, setAmount] = useState("");
  const [text, setText] = useState("");
  const [memo, setMemo] = useState("");
  const recipient = useRecipient(session, text, snapshot.addressId);
  const body = useRef<HTMLDivElement>(null);
  const shown = useRef(step);
  useEffect(() => {
    if (shown.current === step) return;
    shown.current = step;
    body.current?.querySelector<HTMLElement>(FIRST_FIELD)?.focus();
  }, [step]);

  const asset = chosen ?? assets.find(({ id }) => (balanceOf(id) ?? 0n) > 0n)?.id;
  const available = asset === undefined ? undefined : balanceOf(asset);
  const cancel = (): void => goTo("overview");
  const selectAsset = (id: number): void => {
    if (id !== asset) setAmount("");
    setChosen(id);
  };
  const isDetails = step === DETAILS_STEP && asset !== undefined;
  const mode = modeOf(recipient);
  const units = asset === undefined ? 0n : unitsOf(amount, asset);
  const rows: readonly SummaryRow[] = [
    { label: "Source", value: "Private balance" },
    { label: "Asset", value: asset === undefined ? NOT_SET : assetById(asset).code },
    { label: "Amount", value: asset !== undefined && units > 0n ? describe(units, asset) : NOT_SET },
    { label: "Recipient", value: recipientText(recipient) },
    { label: "Route", value: mode.route },
    { label: "Visibility", value: mode.visibility },
  ];

  if (!isDetails) {
    const pending = asset === undefined ? 0n : pendingOf(snapshot, asset);
    const missing = !isRead ? NOT_READ : asset === undefined ? "Select an asset" : available === 0n ? `No ${assetById(asset).code} to send` : undefined;
    const isEmpty = isRead && !assets.some(({ id }) => (balanceOf(id) ?? 0n) > 0n);
    return (
      <Flow
        label="Select what to send"
        onSubmit={() => {
          if (missing !== undefined || asset === undefined) return;
          setChosen(asset);
          setStep(DETAILS_STEP);
        }}
        bar={<FlowBar action="Continue" missing={missing} onCancel={cancel} />}
        side={<Side position={ASSET_STEP} rows={rows} status={mode.status} disclosure={undefined} seed={snapshot.addressId} />}
      >
        <div ref={body} className="stack">
          <AssetChoice selected={asset} balanceOf={balanceOf} onSelect={selectAsset} />
          {asset !== undefined && pending > 0n && (
            <p className="hint">
              {describe(pending, asset)} waiting until ledger {snapshot.reservedUntil}
            </p>
          )}
          {isEmpty && (
            <p className="hint">
              Your sealed balance is empty. <a href={hrefOf("shield")}>Shield public funds</a> or <a href={hrefOf("receive")}>receive a private payment</a> first.
            </p>
          )}
        </div>
      </Flow>
    );
  }

  const draft = draftOf(asset, amount, recipient, memo);
  const intent = toIntent(draft);
  const disclosure = disclose(intent, snapshot.crowd[asset] ?? 0, undefined, snapshot.publicAddress);
  const missing =
    (available === undefined ? NOT_READ : undefined) ??
    recipientProblem(recipient) ??
    amountProblem(amount, asset, available, SHORTAGE) ??
    (recipient.kind === "public" && memo ? "Remove the memo" : undefined) ??
    draftProblem(draft, available ?? 0n, snapshot.addressId);
  return (
    <Flow
      label="Payment details"
      direction={mode.route === UNDECIDED.route ? "From your private balance" : mode.route}
      onBack={() => setStep(ASSET_STEP)}
      onSubmit={() => {
        if (missing === undefined) onReview(intent);
      }}
      bar={<FlowBar action={mode.action} missing={missing} fee={mode.fee} onCancel={cancel} />}
      side={<Side position={DETAILS_STEP} rows={rows} status={mode.status} disclosure={mode === UNDECIDED ? undefined : disclosure} seed={snapshot.addressId} />}
    >
      <div ref={body} className="stack">
        <RecipientField text={text} recipient={recipient} disclosure={disclosure} onText={setText} />
        <Memo memo={memo} recipient={recipient} onMemo={setMemo} />
        <AmountCard label="Amount" asset={asset} amount={amount} available={available} balanceLabel="sealed" onAmount={setAmount} />
      </div>
    </Flow>
  );
}
