import { useEffect, useState } from "react";
import { isStellarAddress } from "../../chain/stellar";
import type { Session } from "../../session";

export function useIsPrivateAddress(session: Session, text: string): boolean {
  const [accepted, setAccepted] = useState<string>();
  useEffect(() => {
    if (!text || isStellarAddress(text)) return;
    let isCurrent = true;
    session.worker.call("addressId", text).then(
      () => isCurrent && setAccepted(text),
      () => undefined,
    );
    return () => {
      isCurrent = false;
    };
  }, [session, text]);
  return accepted !== undefined && accepted === text;
}
