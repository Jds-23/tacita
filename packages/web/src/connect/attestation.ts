const PARTS = 3;
const ALGORITHM = { name: "ECDSA", namedCurve: "P-256" } as const;
const SIGNATURE = { name: "ECDSA", hash: "SHA-256" } as const;

export interface PublicKey {
  readonly publicKey: JsonWebKey;
}

export interface Attestation {
  readonly id: string;
  readonly origin: string;
  readonly isScam: boolean | null;
  readonly isVerified: boolean;
}

interface Claims extends Attestation {
  readonly exp: number;
}

function fromBase64Url(text: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (character) => character.charCodeAt(0));
}

export async function readAttestation(token: string, { publicKey: { crv, kty, x, y } }: PublicKey): Promise<Attestation> {
  const parts = token.split(".");
  const [header, payload, signature] = parts;
  if (parts.length !== PARTS || !header || !payload || !signature) throw new Error("the attestation is malformed");
  const point = { crv, kty, x, y } as JsonWebKey;
  const key = await crypto.subtle.importKey("jwk", point, ALGORITHM, false, ["verify"]);
  const isSigned = await crypto.subtle.verify(SIGNATURE, key, fromBase64Url(signature), new TextEncoder().encode(`${header}.${payload}`));
  if (!isSigned) throw new Error("the attestation has a wrong signature");
  const { exp, id, origin, isScam, isVerified } = JSON.parse(new TextDecoder().decode(fromBase64Url(payload))) as Claims;
  if (!(exp * 1_000 > Date.now())) throw new Error("the attestation has expired");
  return { id, origin, isScam, isVerified: isVerified || isScam === true };
}
