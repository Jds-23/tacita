import { useEffect, useState } from "react";
import { isStellarAddress } from "../../chain/stellar";
import { messageOf } from "../../errors";
import type { Session } from "../../session";

const STELLAR_LIKE = /^[GC][A-Z2-7]+$/;

export type Recipient =
  | { readonly kind: "empty" }
  | { readonly kind: "checking" }
  | { readonly kind: "private"; readonly address: string; readonly id: string }
  | { readonly kind: "public"; readonly address: string }
  | { readonly kind: "own"; readonly problem: string }
  | { readonly kind: "invalid"; readonly problem: string };

interface Answer {
  readonly address: string;
  readonly id?: string;
  readonly problem?: string;
}

function recipientOf(address: string, answer: Answer | undefined, ownId: string): Recipient {
  if (!address) return { kind: "empty" };
  if (isStellarAddress(address)) return { kind: "public", address };
  if (STELLAR_LIKE.test(address)) return { kind: "invalid", problem: "This Stellar address is incomplete or has a typing mistake." };
  if (answer?.address !== address) return { kind: "checking" };
  if (answer.id === undefined) return { kind: "invalid", problem: `This address cannot be used here: ${answer.problem}.` };
  return answer.id === ownId ? { kind: "own", problem: "This is your own address." } : { kind: "private", address, id: answer.id };
}

export function useRecipient(session: Session, text: string, ownId: string): Recipient {
  const [answer, setAnswer] = useState<Answer>();
  const address = text.trim();
  const recipient = recipientOf(address, answer, ownId);
  const isChecking = recipient.kind === "checking";
  useEffect(() => {
    if (!isChecking) return;
    let isWanted = true;
    session.worker.call("addressId", address).then(
      (id) => isWanted && setAnswer({ address, id }),
      (error: unknown) => isWanted && setAnswer({ address, problem: messageOf(error) }),
    );
    return () => {
      isWanted = false;
    };
  }, [session, address, isChecking]);
  return recipient;
}
