// Who Cloudflare Access let through: the request carries a JWT that Access
// signed, checked here against the team's published keys. The Worker never
// trusts a header on its own, so a request that reached it around Access
// is refused.

/// A person Access signed in by email, or the host's runner with its service token.
export type Caller = { kind: "person"; email: string } | { kind: "runner"; client: string };

export interface AccessConfig {
  /// The Zero Trust team's domain, such as `example.cloudflareaccess.com`.
  teamDomain: string;
  /// The Access application's audience tag.
  audience: string;
}

interface Jwk extends JsonWebKey {
  kid?: string;
}

/// Fetches the team's signing keys. Injected so tests can answer without a network.
export type KeyFetcher = (url: string) => Promise<readonly Jwk[]>;

export const fetchKeys: KeyFetcher = async url => {
  const response = await fetch(url, { cf: { cacheTtl: 300 } });
  if (!response.ok) return [];

  const body: unknown = await response.json();
  if (typeof body !== "object" || body === null || !("keys" in body) || !Array.isArray(body.keys)) return [];

  return body.keys.filter((key): key is Jwk => typeof key === "object" && key !== null);
};

const decoder = new TextDecoder();

export function base64url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);

  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

export function fromBase64url(text: string): Uint8Array<ArrayBuffer> | null {
  if (!/^[A-Za-z0-9_-]*$/.test(text)) return null;

  try {
    const binary = atob(text.replaceAll("-", "+").replaceAll("_", "/"));
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);

    return bytes;
  } catch {
    return null;
  }
}

function json(part: string): Record<string, unknown> | null {
  const bytes = fromBase64url(part);
  if (!bytes) return null;

  try {
    const value: unknown = JSON.parse(decoder.decode(bytes));
    return typeof value === "object" && value !== null && !Array.isArray(value) ? Object.fromEntries(Object.entries(value)) : null;
  } catch {
    return null;
  }
}

/// The caller a valid Access token names, or `null` for anything else: a bad
/// signature, another application's token, an expired one. A person's token
/// carries their email; a service token carries its client id as the common
/// name and no email.
export async function caller(jwt: string | null, config: AccessConfig, now: number, keys: KeyFetcher = fetchKeys): Promise<Caller | null> {
  if (!jwt || !config.audience || !config.teamDomain) return null;

  const [head, body, signature, ...rest] = jwt.split(".");
  if (!head || !body || !signature || rest.length > 0) return null;

  const header = json(head), claims = json(body), signed = fromBase64url(signature);
  if (!header || !claims || !signed || header.alg !== "RS256" || typeof header.kid !== "string") return null;

  const issuer = `https://${config.teamDomain}`;
  const jwk = (await keys(`${issuer}/cdn-cgi/access/certs`)).find(key => key.kid === header.kid);
  if (!jwk) return null;

  const key = await crypto.subtle.importKey("jwk", jwk, { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, false, ["verify"]);
  const valid = await crypto.subtle.verify("RSASSA-PKCS1-v1_5", key, signed, new TextEncoder().encode(`${head}.${body}`));
  if (!valid) return null;

  const audiences = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
  const current = typeof claims.exp === "number" && claims.exp > now;
  if (claims.iss !== issuer || !audiences.includes(config.audience) || !current) return null;

  if (typeof claims.email === "string" && claims.email.trim()) return { kind: "person", email: claims.email.trim().toLowerCase() };

  if (typeof claims.common_name === "string" && claims.common_name) return { kind: "runner", client: claims.common_name };

  return null;
}

/// Whether `email` is one of the comma-separated `emails` or at one of the
/// comma-separated `domains`.
export function allowed(email: string, domains: string, emails: string): boolean {
  const at = email.lastIndexOf("@");
  if (at < 1) return false;

  const address = email.toLowerCase();
  if (list(emails).includes(address)) return true;

  return list(domains).includes(address.slice(at + 1));
}

function list(entries: string): string[] {
  return entries.split(",").map(entry => entry.trim().toLowerCase()).filter(Boolean);
}
