// The assistant this app talks to, as Rust says (`assistant`), and what the
// connect screen takes for an address. Pure; connect-view.tsx draws it.

/// Where the address in use came from: the one the app was started with is fixed.
export type AddressSource = "started" | "saved" | "built" | "local";

export interface Assistant {
  /// `iroh:<endpoint id>` or a URL; null while the app has no address.
  address: string | null;
  source: AddressSource | null;
  /// This app's public key, which its assistant is made for.
  key: string;
}

const SOURCES: readonly AddressSource[] = ["started", "saved", "built", "local"];

/// What `assistant` answered, null when it is not an assistant.
export function readAssistant(value: unknown): Assistant | null {
  if (typeof value !== "object" || value === null) return null;
  const { address, source, key } = value as Record<string, unknown>;
  if (typeof key !== "string") return null;
  if (address !== null && typeof address !== "string") return null;
  const from = SOURCES.find(known => known === source) ?? null;
  return { address, source: address === null ? null : from, key };
}

/// Whether the address can be changed here. One the app was started with wins until it quits.
export function canChange(assistant: Assistant): boolean {
  return assistant.source !== "started";
}

/// What was typed in the address field.
export type AddressRead =
  | { kind: "empty" }
  | { kind: "invalid" }
  /// `address` is `iroh:` and 64 hex digits.
  | { kind: "address"; address: string };

export const BAD_ADDRESS = "That is not an assistant's address. It starts with iroh: and has 64 letters and numbers after it.";

const LINK = "thingy://assistant";

/// Reads `iroh:<64 hex>`, the 64 hex alone, or a `thingy://assistant?address=` link that
/// carries either. Rust checks it again before it is saved.
export function readAddress(typed: string): AddressRead {
  let text = typed.trim();
  if (!text) return { kind: "empty" };

  if (text.toLowerCase().startsWith(LINK)) {
    const carried = linkedAddress(text);
    if (carried === null) return { kind: "invalid" };
    text = carried.trim();
  }

  const id = text.startsWith("iroh:") ? text.slice(5) : text;
  return /^[0-9a-f]{64}$/i.test(id) ? { kind: "address", address: `iroh:${id.toLowerCase()}` } : { kind: "invalid" };
}

function linkedAddress(link: string): string | null {
  return linkPart(link, "address");
}

/// The code in an invitation link, `thingy://assistant?address=…&code=…`; null in anything else.
export function readInvitation(typed: string): string | null {
  const text = typed.trim();
  return text.toLowerCase().startsWith(LINK) ? linkPart(text, "code") : null;
}

function linkPart(link: string, name: "address" | "code"): string | null {
  try { return new URL(link).searchParams.get(name); }
  catch { return null; }
}
