import { type PublicKey, readAttestation } from "./attestation";
import type { Carried } from "./relay-channel";
import type { Trust } from "./source";

const KEY_URL = "https://verify.walletconnect.org/v3/public-key";
const LIMIT = 8_000;
const MAXIMUM_TOKEN_LENGTH = 8_192;

let knownKey: PublicKey | undefined;

function readToken(value: unknown): Carried | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const { token, messageId } = value as Readonly<Record<string, unknown>>;
  return typeof token === "string" && token.length <= MAXIMUM_TOKEN_LENGTH && typeof messageId === "string" ? { token, messageId } : undefined;
}

async function fetchKey(signal: AbortSignal): Promise<PublicKey> {
  const response = await fetch(KEY_URL, { signal, credentials: "omit", referrerPolicy: "no-referrer" });
  if (!response.ok) throw new Error("the attestation key could not be read");
  return (await response.json()) as PublicKey;
}

async function trustOf({ token, messageId }: Carried, claimed: string, signal: AbortSignal): Promise<Trust> {
  const isKeyKnown = knownKey !== undefined;
  knownKey ??= await fetchKey(signal);
  const attestation = await readAttestation(token, knownKey).catch(async (error: unknown) => {
    if (!isKeyKnown) throw error;
    knownKey = await fetchKey(signal);
    return readAttestation(token, knownKey);
  });
  if (attestation.id !== messageId || !attestation.isVerified) return "unverified";
  if (attestation.isScam === true) return "scam";
  return attestation.origin === claimed ? "verified" : "mismatch";
}

export async function verifyOrigin(attestation: unknown, claimed: string): Promise<Trust> {
  const carried = readToken(attestation);
  if (!carried) return "unverified";
  return trustOf(carried, claimed, AbortSignal.timeout(LIMIT)).catch(() => "unverified");
}
