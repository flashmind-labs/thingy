// Publishing the server on the owner's Cloudflare domain, as Settings shows it.

/// What the server calls Cloudflare among the assistant's apps, for its tools and rules.
export const CLOUDFLARE_APP = "mcp_cloudflare-account";

export interface CloudflareZone { id: string; name: string }

export interface CloudflareSite {
  url: string;
  connected: boolean;
  /// Why the address does not reach the server; null while connected.
  problem: string | null;
  /// False for an address from before share links, which lets only webhooks through.
  share_page: boolean;
}

export interface CloudflareState {
  /// Why this server cannot publish; null when it can.
  unavailable: string | null;
  /// Only the server's owner may change anything.
  can_change: boolean;
  signed_in: boolean;
  zones: CloudflareZone[];
  published: CloudflareSite | null;
  /// The address whose tunnel and record a stop left on Cloudflare.
  leftover: string | null;
  /// Whether that address can be published again without a sign-in.
  can_restart: boolean;
  /// Whether the assistant may use the sign-in; null from a server too old for it.
  assistant: boolean | null;
}

export interface CloudflareRecord { kind: string; content: string }

export interface CloudflarePublished { state: CloudflareState; in_use: CloudflareRecord[] }

/// The line under Cloudflare in Integrations; null leaves the row out.
export function cloudflareSubtitle(state: CloudflareState | null): string | null {
  if (state === null) return null;
  if (state.published !== null) return state.published.connected ? state.published.url : `${state.published.url} is not connected`;
  if (!state.can_change) return null;
  if (state.unavailable !== null) return state.unavailable;
  return state.leftover !== null ? `${state.leftover} is stopped` : "Give webhooks and share links an address on your own domain";
}

/// What the internet reaches at an address that works.
export const cloudflareOpen = (site: CloudflareSite) => site.share_page
  ? "Connected. Only webhooks and the page of share links are open."
  : "Connected. Only webhooks are open. To share chats too, stop publishing, then publish again.";

/// What the card shows. `leftover` is an address still to remove from Cloudflare.
export type CloudflareCard =
  | { kind: "hidden" }
  | { kind: "unavailable"; why: string }
  | { kind: "published"; site: CloudflareSite }
  | { kind: "sign_in"; leftover: string | null }
  | { kind: "pick"; zones: CloudflareZone[]; leftover: string | null };

/// `desktop` is false in the web app, where the sign-in cannot come back.
export function cloudflareCard(state: CloudflareState | null, desktop: boolean): CloudflareCard {
  if (state === null) return { kind: "hidden" };
  if (state.published !== null) return { kind: "published", site: state.published };
  if (!state.can_change) return { kind: "hidden" };
  if (state.unavailable !== null) return { kind: "unavailable", why: state.unavailable };
  if (!desktop) return { kind: "unavailable", why: "Use the desktop app to publish this server with Cloudflare." };
  return state.signed_in
    ? { kind: "pick", zones: state.zones, leftover: state.leftover }
    : { kind: "sign_in", leftover: state.leftover };
}

/// The address `name` gives on `zone`, or why it cannot be one. Empty is the domain itself.
export function addressOf(name: string, zone: CloudflareZone): { host: string } | { error: string } {
  const label = name.trim().toLowerCase();
  if (label === "") return { host: zone.name };
  return /^(?!-)[a-z0-9-]{1,63}(?<!-)$/.test(label)
    ? { host: `${label}.${zone.name}` }
    : { error: "Use letters, numbers and hyphens, such as thingy." };
}

export function replaceQuestion(host: string, records: CloudflareRecord[]): string {
  const now = records.map(record => `${record.kind} ${record.content}`).join(", ");
  return `${host} already points to ${now}. Replace it?`;
}

/// Whether to look again soon: the address was just made, or stopped answering.
export function cloudflareUnsettled(state: CloudflareState | null): boolean {
  return state !== null && state.published !== null && !state.published.connected;
}
