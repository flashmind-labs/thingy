// Sharing a chat with another person's Thingy, with no page behind it: what
// the server lists, how a share link reads, and what the windows say of both.
import { plural } from "../ui/format.ts";

/// Who wrote a shared message (`Speaker`).
export type Speaker = "user" | "assistant";
export interface SharedText { from: Speaker; text: string; sent_at: number }
/// The text of a chat, as it is sent (`SharedCopy`).
export interface SharedCopy { title: string; messages: SharedText[] }

/// Why the server can make no link: it has no public address, no plain https one, or one from
/// Cloudflare that lets only webhooks through (`AddressProblem`).
export type AddressProblem = "missing" | "not_https" | "publish_again" | "unknown";
/// `can_set` when the user may set the server's address (`NoShareAddress`).
export interface NoShareAddress { problem: AddressProblem; can_set: boolean }
/// What a link would send now (`SharePreview`). `digest` goes back with `make_share`, which refuses another text.
export interface SharePreview { copy: SharedCopy; digest: string; no_address: NoShareAddress | null }

export type ShareState = "open" | "bound" | "delivered" | "cancelled" | "expired" | "unknown";
/// A share the user made (`MadeShare`). `url` is a secret, only in the answer to `make_share`.
/// `copy_sent` once the whole copy went out, which the other Thingy can have before it says so.
export interface MadeShare { id: string; session_id: string; title: string; url: string | null; state: ShareState; copy_sent: boolean; expires_at: number }
/// A Thingy that waits for the user's approval (`ShareRequest`). `person` is a name the user
/// saved; `claimed_name` is what the other side calls itself, which nothing checks. `id` names one
/// code, and `card` stays when the other side starts over with another.
export interface ShareRequest { id: string; card: string; share_id: string; title: string; code: string; claimed_name: string | null; person: string | null }
export interface SharePerson { id: string; name: string }

export type IncomingState = "waiting" | "ready" | "unavailable" | "added" | "unknown";
export type IncomingRefusal = "unavailable" | "too_long" | "too_complex" | "no_text" | "unknown";
/// A share the user opened from someone's link (`IncomingShare`). `from` is a name the user
/// saved. `code` is `null` until the other Thingy answered.
export interface IncomingShare {
  id: string; code: string | null; state: IncomingState; title: string | null; copy: SharedCopy | null;
  newest_only: boolean; refusal: IncomingRefusal | null; from: string | null;
}

// ---------- Links ----------

/// What pasted text or an opened link holds. `server` is the short form of the ID of the
/// Thingy it names.
export type ReadLink = { kind: "link"; link: string; server: string } | { kind: "newer" } | { kind: "none" };

const APP_LINK = /thingy:\/\/share\/?#([\w-]+)/i;
/// An https address with a fragment, which can be a share link on its sender's server.
const WEB_LINK = /https:\/\/[^\s#]+#([\w-]+)/gi;
const BARE = /^[\w-]+$/;
const VERSION = 1;
/// The version, the server's ID and the secret (`ShareTicket`).
const TICKET_BYTES = 1 + 32 + 32;
/// The bytes of a server's ID that name it to a person, as the server logs it.
const SHORT_ID = 5;

/// The ticket of the first web link in `text`. The sender chose its host, so nothing here opens
/// the host, or shows it as a sign of who sent the link.
function webTicket(text: string): string | null {
  for (const [link, ticket] of text.matchAll(WEB_LINK)) {
    if (ticket !== undefined && onSharePage(link)) return ticket;
  }
  return null;
}
function onSharePage(link: string): boolean {
  try {
    const { username, password, pathname } = new URL(link);
    return username === "" && password === "" && /\/s\/?$/.test(pathname);
  } catch {
    return false;
  }
}

/// Reads a share link out of `text`, as `ShareTicket` does, with other words around it allowed.
export function readLink(text: string): ReadLink {
  const input = text.trim();
  const ticket = APP_LINK.exec(input)?.[1] ?? webTicket(input) ?? (BARE.test(input) ? input : null);
  const bytes = ticket === null ? null : ticketBytes(ticket);
  if (ticket === null || bytes === null || bytes.length < 1 + 32) return { kind: "none" };
  if (bytes[0] !== VERSION) return { kind: "newer" };
  if (bytes.length !== TICKET_BYTES) return { kind: "none" };

  const server = Array.from(bytes.subarray(1, 1 + SHORT_ID), byte => byte.toString(16).padStart(2, "0")).join("");
  return { kind: "link", link: `thingy://share#${ticket}`, server };
}

function ticketBytes(ticket: string): Uint8Array | null {
  try {
    return Uint8Array.from(atob(ticket.replaceAll("-", "+").replaceAll("_", "/")), char => char.charCodeAt(0));
  } catch {
    return null;
  }
}

// ---------- Lists ----------

/// The links of chat `session` that still work.
export const openLinks = (made: readonly MadeShare[], session: string | null, now = Date.now()) =>
  made.filter(share => share.session_id === session && (share.state === "open" || share.state === "bound") && share.expires_at > now);

/// How many shares ask for the user in the bell: requests, and copies that came or did not.
export const waitingShares = (requests: readonly ShareRequest[], incoming: readonly IncomingShare[]) =>
  requests.length + incoming.filter(share => share.state === "ready" || share.state === "unavailable").length;

// ---------- Words ----------

const HOUR = 3_600_000, DAY = 24 * HOUR;

/// When a link stops working, such as "expires in 6 days".
export function expires(at: number, now = Date.now()): string {
  const left = at - now;
  if (left < HOUR) return "expires in less than an hour";
  return `expires in ${left < DAY ? plural(Math.floor(left / HOUR), "hour", "hours") : plural(Math.round(left / DAY), "day", "days")}`;
}

/// What an open link is, to the person who made it.
export const linkSaid = (share: MadeShare) => `${share.state === "bound" ? "Link for one person, not used yet" : "Open link"}, ${expires(share.expires_at)}`;

const REFUSED: Record<IncomingRefusal, string> = {
  unavailable: "There is no chat for you at this link. It may be used, cancelled, refused or too old. Ask for a new link.",
  too_long: "This chat is too long to add.",
  too_complex: "This chat has text that is too complex to check, so nothing of it was kept.",
  no_text: "This chat has no text.",
  unknown: "This chat could not be fetched. Ask for a new link.",
};
export const refused = (share: IncomingShare) => REFUSED[share.refusal ?? "unknown"];

export const NEWEST_ONLY = "This chat is long. The assistant starts with only the newest part, and reads the rest when it needs it.";

const NO_ADDRESS: Record<AddressProblem, string> = {
  missing: "Sharing needs a public https address for this server. The link that you send starts with it.",
  not_https: "Sharing needs a public address that starts with https:// and has no user name in it. The one of this server does not.",
  publish_again: "The address that Cloudflare gives this server lets only webhooks through. To share chats, stop publishing, then publish again.",
  unknown: "This server has no address that share links can use.",
};
/// What keeps the server from making a link, and who can change that.
export const noAddress = ({ problem, can_set }: NoShareAddress) => `${NO_ADDRESS[problem] ?? NO_ADDRESS.unknown}${can_set ? "" : " Only the owner of the server can change that, so ask them."}`;

/// A failed command as a sentence. `gone` says what a "not found" means.
export function failure(error: unknown, gone: string): string {
  const text = (error instanceof Error ? error.message : String(error)).trim();
  if (/^not found$/i.test(text)) return gone;
  return `${text.charAt(0).toUpperCase()}${text.slice(1)}${/[.!?]$/.test(text) ? "" : "."}`;
}
