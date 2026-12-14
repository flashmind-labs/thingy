// The login token the server reads: `<payload>.<signature>`, both unpadded
// base64url. The payload is JSON; the signature is Ed25519 over the
// payload's characters (crates/server/src/account/login.rs).

/// What a token says. `sub` names the login for good, so it must not change
/// when a person's display name does.
export interface Claims {
  v: 1;
  /// The code the app asked the server for; it only works for that app's key.
  code: string;
  sub: string;
  email: string;
  name: string | null;
  /// Seconds since the Unix epoch.
  exp: number;
}

/// How long a token stays good. The server's code lasts ten minutes.
export const TOKEN_TTL_SECONDS = 300;

const encoder = new TextEncoder();
// PKCS#8 for an Ed25519 key is this header and then the 32 secret bytes.
const PKCS8_ED25519 = [0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];

export function base64url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);

  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

export function fromBase64url(text: string): Uint8Array | null {
  if (!/^[A-Za-z0-9_-]*$/.test(text)) return null;

  try {
    const binary = atob(text.replaceAll("-", "+").replaceAll("_", "/"));
    return Uint8Array.from(binary, char => char.charCodeAt(0));
  } catch {
    return null;
  }
}

function fromHex(hex: string): Uint8Array | null {
  const clean = hex.trim();
  if (!/^[0-9a-fA-F]{64}$/.test(clean)) return null;

  return Uint8Array.from(clean.match(/../g) ?? [], pair => Number.parseInt(pair, 16));
}

/// The signing key from its 32 secret bytes as hex, or `null` when it is not one.
export async function signingKey(secretHex: string): Promise<CryptoKey | null> {
  const secret = fromHex(secretHex);
  if (!secret) return null;

  const pkcs8 = new Uint8Array([...PKCS8_ED25519, ...secret]);
  return crypto.subtle.importKey("pkcs8", pkcs8, { name: "Ed25519" }, false, ["sign"]);
}

export async function signToken(claims: Claims, key: CryptoKey): Promise<string> {
  const payload = base64url(encoder.encode(JSON.stringify(claims)));
  const signature = await crypto.subtle.sign({ name: "Ed25519" }, key, encoder.encode(payload));

  return `${payload}.${base64url(new Uint8Array(signature))}`;
}
