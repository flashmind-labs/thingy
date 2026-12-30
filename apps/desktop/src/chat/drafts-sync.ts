// Keeps each chat's unsent draft locally and on the server, so switching chats or devices
// preserves what was typed. A new chat's draft stays local until the chat begins.

import { z } from "zod/v4";
import { changeListeners, live, S, type LinkState } from "../bar/core.ts";
import { LV } from "../bar/live.ts";
import { onShownChange } from "../ui/active.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { chatAsk } from "./chat-shell.tsx";
import { expandDraft, hasPillTexts } from "./compose.ts";

export type DraftSaveTiming = "immediate" | "debounced" | "local";

interface StoredDrafts {
  readonly chats: Readonly<Record<string, string>>;
  readonly fresh: string;
}

const DRAFTS_KEY = "chat.drafts";
const WAITING_KEY = "chat.drafts.waiting";
const SAVE_PAUSE_MS = 400;
const MAX_DRAFT_BYTES = 256 * 1024;

const EMPTY_DRAFTS: StoredDrafts = { chats: {}, fresh: "" };
const STORED_DRAFTS: z.ZodType<StoredDrafts> = z.object({
  chats: z.record(z.string(), z.string()),
  fresh: z.string(),
});

const WAITS = ["changed"] as const;
type DraftWait = (typeof WAITS)[number];
const STORED_WAITS = z.record(z.string(), z.enum(WAITS));

const encoder = new TextEncoder();
/// Raw field text containing paste pills for this window session, keyed by session id (null for new chat).
const rawDrafts = new Map<string | null, string>();

/// Whether the server has no such chat, as the app and the browser each word it.
const gone = (error: unknown) => /^(Error: )?not found$/i.test(String(error).trim());

function storedDrafts(): StoredDrafts {
  try {
    return STORED_DRAFTS.safeParse(JSON.parse(localStorage.getItem(DRAFTS_KEY) ?? "null")).data ?? EMPTY_DRAFTS;
  } catch {
    return EMPTY_DRAFTS;
  }
}

function saveStoredDrafts(drafts: StoredDrafts) {
  try {
    if (drafts.fresh === "" && Object.keys(drafts.chats).length === 0) localStorage.removeItem(DRAFTS_KEY);
    else localStorage.setItem(DRAFTS_KEY, JSON.stringify(drafts));
  } catch {}
}

/// The expanded text draft stored for `session` (`null` for an unsent new chat).
export function draftOf(session: string | null): string {
  const drafts = storedDrafts();
  return session === null ? drafts.fresh : (drafts.chats[session] ?? "");
}

/// The text to place in `session`'s composer field, keeping in-memory paste pills while valid.
export function fieldDraftOf(session: string | null): string {
  const saved = draftOf(session);
  const raw = rawDrafts.get(session) ?? null;
  return raw !== null && hasPillTexts(raw) && expandDraft(raw) === saved ? raw : saved;
}

function putStoredDraft(session: string | null, text: string) {
  const current = storedDrafts();
  const raw = rawDrafts.get(session) ?? null;
  if (raw !== null && expandDraft(raw) !== text) rawDrafts.delete(session);

  if (session === null) {
    saveStoredDrafts({ ...current, fresh: text });
    return;
  }

  const { [session]: _, ...others } = current.chats;
  saveStoredDrafts({ ...current, chats: text === "" ? others : { ...others, [session]: text } });
}

function waiting(): Record<string, DraftWait> {
  try {
    return STORED_WAITS.safeParse(JSON.parse(localStorage.getItem(WAITING_KEY) ?? "null")).data ?? {};
  } catch {
    return {};
  }
}

function setWait(chat: string, wait: DraftWait | null) {
  const { [chat]: _, ...others } = waiting();
  try {
    const next = wait === null ? others : { ...others, [chat]: wait };
    if (Object.keys(next).length === 0) localStorage.removeItem(WAITING_KEY);
    else localStorage.setItem(WAITING_KEY, JSON.stringify(next));
  } catch {}
}

const save = (chat: string, draft: string) => invoke("set_chat_draft", { id: chat, draft });

function applyToOpenChat(session: string | null, text: string) {
  if (S.view !== "chat" || S.session !== session || LV.on) return;
  const ask = chatAsk.current;
  if (!ask || expandDraft(ask.value) === text) return;
  ask.value = text;
  ask.dispatchEvent(new Event("draft-replaced"));
}

/// Brings `chat`'s draft here and on the server together. Throws when the server does not answer,
/// as one from before it kept drafts does not, and leaves local changes waiting.
async function settle(chat: string) {
  const wait = waiting()[chat] ?? null;

  try {
    if (wait === "changed") {
      const sent = draftOf(chat);
      if (encoder.encode(sent).length > MAX_DRAFT_BYTES) {
        setWait(chat, null);
        return;
      }
      await save(chat, sent);
      if (draftOf(chat) === sent) setWait(chat, null);
      return;
    }

    const server = z.string().parse(await invoke("chat_draft", { id: chat }));
    // Changed here meanwhile: that change is next in line.
    if (waiting()[chat] === "changed") return;

    putStoredDraft(chat, server);
    applyToOpenChat(chat, server);
  } catch (error) {
    if (!gone(error)) throw error;
    // A new chat's first message creates the session on the server; a draft typed while that
    // message is on its way still has to follow it.
    if (wait === "changed" && !live.has(chat)) {
      setWait(chat, null);
      putStoredDraft(chat, "");
    }
  }
}

// One at a time, so drafts reach the server in the order they were edited.
let queue: Promise<void> = Promise.resolve();
let timer: ReturnType<typeof setTimeout> | null = null;

function clearTimer() {
  if (timer !== null) {
    clearTimeout(timer);
    timer = null;
  }
}

/// Settles the open chat, then every chat that waits, until one goes unanswered.
function settleDrafts() {
  if (S.link !== "linked") return;

  queue = queue.then(async () => {
    const open = S.session;
    if (open !== null) await settle(open);

    for (const chat of Object.keys(waiting())) if (chat !== open) await settle(chat);
  }).catch(() => {});
}

/// Cancels any debounce pause and syncs drafts with the server now.
export function flushDrafts() {
  clearTimer();
  settleDrafts();
}

/// Records `rawValue` as the open chat's draft and schedules or flushes its server save.
export function noteDraft(rawValue: string, timing: DraftSaveTiming) {
  const session = S.session;
  const expanded = expandDraft(rawValue);
  if (rawValue !== expanded) rawDrafts.set(session, rawValue);
  else rawDrafts.delete(session);

  const previous = draftOf(session);
  putStoredDraft(session, expanded);
  if (session === null) return;

  const alreadyWaiting = waiting()[session] === "changed";
  if (expanded === previous && !alreadyWaiting) return;

  setWait(session, "changed");
  clearTimer();
  if (timing === "immediate") settleDrafts();
  else if (timing === "debounced") timer = setTimeout(() => { timer = null; settleDrafts(); }, SAVE_PAUSE_MS);
}

/// Drops any local draft or pending save for a deleted chat.
export function forgetDraft(chat: string) {
  rawDrafts.delete(chat);
  putStoredDraft(chat, "");
  setWait(chat, null);
}

let openSession = S.session;
let wasInChat = S.view === "chat";
changeListeners.push(now => {
  const inChat = now.view === "chat";
  if (now.session === openSession && inChat === wasInChat) return;
  openSession = now.session;
  wasInChat = inChat;
  flushDrafts();
});
onShownChange(shown => {
  if (shown) settleDrafts();
  else if (timer !== null) flushDrafts();
});
window.addEventListener("focus", () => settleDrafts());
window.addEventListener("pagehide", () => { if (timer !== null) flushDrafts(); });
window.addEventListener("storage", event => {
  if (event.key !== DRAFTS_KEY) return;
  applyToOpenChat(S.session, draftOf(S.session));
});
void listen<LinkState>("link-state", event => { if (event.payload === "linked") settleDrafts(); });
void listen("reconnected", () => settleDrafts());
