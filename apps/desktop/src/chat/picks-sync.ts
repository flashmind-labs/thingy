// Keeps the model and thinking level picked in a chat on the server, so they follow the chat to
// every device. This device's copy is what a message sends and what shows before the server answers.

import { z } from "zod/v4";
import { changeListeners, live, S, type LinkState } from "../bar/core.ts";
import { onShownChange } from "../ui/active.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { modelPickOf, putModelPick, setModelPick } from "./model.ts";
import { putThinkingPick, setPick, thinkingPickOf } from "./thinking.ts";
import { THINKING_LEVELS, type ThinkingLevel } from "./thinking-state.ts";

interface ChatPick { model: string | null; thinking: ThinkingLevel | null }

const PICK: z.ZodType<ChatPick> = z.object({ model: z.string().nullable(), thinking: z.enum(THINKING_LEVELS).nullable().catch(null) });

/// Why a chat's picks here wait for the server: changed here, so they replace the server's, or
/// kept here from before the server kept any, so they give way to them.
const WAITS = ["changed", "kept"] as const;
type Wait = (typeof WAITS)[number];

const STORE_KEY = "chat.picks.waiting";
const STORED = z.record(z.string(), z.enum(WAITS));

const pickOf = (chat: string): ChatPick => ({ model: modelPickOf(chat), thinking: thinkingPickOf(chat) });
const same = (a: ChatPick, b: ChatPick) => a.model === b.model && a.thinking === b.thinking;
/// Whether the server has no such chat, as the app and the browser each word it.
const gone = (error: unknown) => /^(Error: )?not found$/i.test(String(error).trim());
const NONE: ChatPick = { model: null, thinking: null };

function waiting(): Record<string, Wait> {
  try { return STORED.safeParse(JSON.parse(localStorage.getItem(STORE_KEY) ?? "null")).data ?? {}; } catch { return {}; }
}

function setWait(chat: string, wait: Wait | null) {
  const { [chat]: _, ...others } = waiting();
  try { localStorage.setItem(STORE_KEY, JSON.stringify(wait === null ? others : { ...others, [chat]: wait })); } catch {}
}

/// Picks made before the server kept any wait for it, once.
function keepEarlierPicks() {
  try {
    if (localStorage.getItem(STORE_KEY) !== null) return;
    const chats = ["chat.model", "chat.thinking"].flatMap(key => {
      const stored = z.object({ chats: z.record(z.string(), z.unknown()) }).safeParse(JSON.parse(localStorage.getItem(key) ?? "null"));
      return stored.success ? Object.keys(stored.data.chats) : [];
    });
    localStorage.setItem(STORE_KEY, JSON.stringify(Object.fromEntries(chats.map(chat => [chat, "kept"]))));
  } catch {}
}

const save = (chat: string, pick: ChatPick) => invoke("set_chat_pick", { id: chat, pick });

/// Brings `chat`'s picks here and on the server together. Throws when the server does not
/// answer, as one from before it kept picks does not, and leaves them waiting.
async function settle(chat: string) {
  const wait = waiting()[chat] ?? null;

  try {
    if (wait === "changed") {
      const sent = pickOf(chat);
      await save(chat, sent);
      if (same(pickOf(chat), sent)) setWait(chat, null);
      return;
    }

    const server = PICK.parse(await invoke("chat_pick", { id: chat }));
    // Changed here meanwhile: that change is next in line.
    if (waiting()[chat] === "changed") return;

    const here = pickOf(chat);
    if (wait === "kept" && same(server, NONE) && !same(here, NONE)) {
      await save(chat, here);
      if (waiting()[chat] === "changed") return;
    } else {
      putModelPick(chat, server.model);
      putThinkingPick(chat, server.thinking);
    }

    if (wait !== null) setWait(chat, null);
  } catch (error) {
    if (!gone(error)) throw error;
    // The server makes a chat with the picks of its first message. A change made while that
    // message is on its way still has to follow it.
    if (wait === "kept" || (wait === "changed" && !live.has(chat))) setWait(chat, null);
  }
}

// One at a time, so the picks reach the server in the order they were made.
let queue: Promise<void> = Promise.resolve();

/// Settles the open chat, then every chat that waits, until one goes unanswered.
function settlePicks() {
  if (S.link !== "linked") return;

  queue = queue.then(async () => {
    const open = S.session;
    if (open !== null) await settle(open);

    for (const chat of Object.keys(waiting())) if (chat !== open) await settle(chat);
  }).catch(() => {});
}

function changedHere() {
  if (S.session === null) return;
  setWait(S.session, "changed");
  settlePicks();
}

/// Picks `model` for the open chat, or for the new chat about to begin; null follows Settings.
export function pickModel(model: string | null) {
  setModelPick(model);
  changedHere();
}

/// Picks `level` for the open chat, or for the new chat about to begin; null follows Settings.
export function pickThinking(level: ThinkingLevel | null) {
  setPick(level);
  changedHere();
}

/// `chat` has just begun with the picks made for a new chat, which its first message carries.
/// They wait too, for a server that does not keep them from it.
export function beganWithPicks(chat: string) {
  if (!same(pickOf(chat), NONE)) setWait(chat, "kept");
}

keepEarlierPicks();
let open = S.session;
changeListeners.push(now => {
  if (now.session === open) return;
  open = now.session;
  settlePicks();
});
onShownChange(shown => { if (shown) settlePicks(); });
void listen<LinkState>("link-state", event => { if (event.payload === "linked") settlePicks(); });
