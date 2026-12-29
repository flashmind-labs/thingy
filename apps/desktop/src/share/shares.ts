// The user's shares, kept current from the server, and what the user does
// with them. Entry of share/: `mountShares`.
import { createStore } from "zustand";
import { S } from "../bar/core.ts";
import { invoke, listen } from "../ui/tauri.ts";
import type { IncomingShare, MadeShare, SharePerson, ShareRequest } from "./share-state.ts";

export interface Shares { made: MadeShare[]; requests: ShareRequest[]; incoming: IncomingShare[]; people: SharePerson[] }
const NONE: Shares = { made: [], requests: [], incoming: [], people: [] };

/// What the server lists, without the text of any chat.
export const shares = createStore<Shares>(() => NONE);

let reading: Promise<void> | null = null, again = false;

/// Reads the lists. A call during a read ends after one more, so what it
/// waits for is never older than the call.
export function loadShares(): Promise<void> {
  if (reading) { again = true; return reading; }

  reading = (async () => {
    do { again = false; await read(); } while (again);
  })().finally(() => { reading = null; });
  return reading;
}

async function read() {
  if (S.link !== "linked") { shares.setState(NONE); return; }
  const fill = async <K extends keyof Shares>(name: K, command: string, args: Record<string, unknown> = {}) => {
    try {
      const listed = await invoke<Shares[K] | null>(command, args);
      const change: Partial<Shares> = { [name]: listed ?? [] };
      shares.setState(change);
    } catch {
      // `invoke` logged it; what was listed stays.
    }
  };
  await Promise.all([fill("made", "list_shares"), fill("requests", "list_share_requests"), fill("incoming", "list_incoming_shares", { copyOf: null }), fill("people", "list_share_people")]);
}

/// Cancels share `id`. "delivered" when the copy had arrived first, which the list says after.
export async function cancelShare(id: string): Promise<"cancelled" | "delivered"> {
  const refusal: { error: unknown } | null = await invoke("cancel_share", { id }).then(() => null, (error: unknown) => ({ error }));
  await loadShares();
  if (shares.getState().made.find(share => share.id === id)?.state === "delivered") return "delivered";
  if (refusal) throw refusal.error;
  return "cancelled";
}
export const CANCELLED = { cancelled: "The link is cancelled.", delivered: "It arrived before you cancelled it. They have their copy." } as const;

/// Share `id` as it is now, with its text; `null` once it is answered.
export async function readIncoming(id: string): Promise<IncomingShare | null> {
  const listed = await invoke<IncomingShare[] | null>("list_incoming_shares", { copyOf: id });
  return listed?.find(share => share.id === id) ?? null;
}

// ---------- Chats that were added ----------

/// Who shared each chat the lists named so far, by its ID: a name the user saved, or a code.
/// The chat list keeps its newest rows only, so an older chat finds its sender here.
export const senders = createStore<Readonly<Record<string, string>>>(() => ({}));
export function noteSenders(chats: readonly { id: string; shared_from?: string | null }[]) {
  const known = senders.getState();
  const fresh = chats.flatMap(({ id, shared_from }) => shared_from && known[id] !== shared_from ? [[id, shared_from] as const] : []);
  if (fresh.length) senders.setState(Object.fromEntries(fresh));
}

/// Chats added here whose assistant started with only the newest part. The server says so
/// only until a chat is added, so this app remembers it.
const NEWEST_ONLY_KEY = "thingy.share.newestOnly";
function newestOnly(): string[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(NEWEST_ONLY_KEY) ?? "[]");
    return Array.isArray(kept) ? kept.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
}
export const startedWithNewest = (id: string | null) => id !== null && newestOnly().includes(id);
export function noteNewestOnly(id: string) {
  try {
    localStorage.setItem(NEWEST_ONLY_KEY, JSON.stringify([...newestOnly().filter(kept => kept !== id), id]));
  } catch {
    // Storage may be unavailable.
  }
}

/// Keeps the lists current.
export function mountShares() {
  for (const name of ["shares-changed", "link-state", "reconnected"]) listen(name, () => { void loadShares(); });
}

/// Hands `opened` each share link the app is opened with, and the one that started it. Called
/// once the window knows whether it is signed in.
export function followLinks(opened: (link: string) => void) {
  const take = async () => {
    const link = await invoke<string | null>("take_share_link").catch(() => null);
    if (link) opened(link);
  };
  listen("share-link", () => { void take(); });
  void take();
}
