import { turnState } from "./turn-state.ts";
import { replyHtml } from "./turn-steps-state.ts";
import { dropFrom, dropTurns, setView, shownTurn, turnsFrom, turnsOf, viewOf, type StoppedView, type Turn } from "./transcript.ts";
import { askText, newTurn } from "./turns.ts";
import { body, scrollDown } from "./chat.ts";
import { follow, runTurn, sendPrompt, startRun } from "./runs.ts";
import { here, live, S, stopping } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { invoke } from "../ui/tauri.ts";
import { modelToSend } from "./model.ts";
import { thinkingToSend } from "./thinking.ts";
import { mentionsIn } from "./mentions.tsx";
import type { AskFile } from "./attach.ts";
import { refreshSession } from "./history.ts";
import { savedAt } from "./history-state.ts";
import { loadPic, notice, type PicRef } from "./media.ts";
import { queueIn } from "./queue.ts";
import { EDIT_LOCKED } from "./prompt-editor-view.tsx";
import type { Attachment, QueuedPrompt } from "./queue-state.ts";

// ---------- Reply actions ----------

/// The stopped row view for `turn`, bound to `turn` itself so Retry drops it.
export function stoppedView(turn: Turn, said: string | null = null): StoppedView {
  return { message: said, retry: turnState(turn).user ? () => void rerun(turn) : null };
}

/// Retry under a reply that stopped, which sends the prompt again, for a
/// prompt sent from this chat. `said` is why, when the user did not stop it.
export function stoppedRow(turn: Turn, said: string | null = null) {
  setView(turn, { stopped: stoppedView(turn, said) });
}

/// Keep the reply time when the agent name arrives after the text.
export function replyActs(turn: Turn, at: number | null = null) {
  const copy = !!replyText(replyHtml(turnState(turn).steps)), agent = turnState(turn).agent ?? null;
  setView(turn, { actions: copy || agent ? { copy, agent, at: copy ? at ?? viewOf(turn).actions?.at ?? null : null } : null });
}

/// The words of a reply's markup, as the reader sees them.
function replyText(html: string | null) {
  if (!html) return "";
  const markup = document.createElement("template");
  markup.innerHTML = html;
  return markup.content.textContent?.trim() ?? "";
}

/// Sends `turn`'s prompt again, dropping it and the turns after it first.
/// The server finds the prompt by its time, once the chat has it from the
/// server, else by its words. The server picks the model, as for any prompt.
/// One with pictures or files goes out with them again.
export async function rerun(turn: Turn) {
  const id = S.session, busy = here();
  if (!id || busy?.run || busy?.approval) return;
  const at = turnState(turn).messageAt, question = askText(turn), { pictures, files } = viewOf(turn);

  // With no words it had some, even when they are not shown yet.
  if (!question || pictures?.length || files?.length) {
    await resendEdited(turn, question).catch((error: unknown) => notice(error instanceof Error ? error.message : String(error), { bad: true }));
    return;
  }

  const mentions = mentionsIn(question);
  dropFrom(turn);
  const fresh = newTurn(question, undefined, undefined, mentions);
  turnState(fresh).user = true;
  startRun(id, fresh, null);
  refreshHints();
  scrollDown();
  await stopping.get(id);
  let refused = false;
  await runTurn(id, fresh, invoke("rerun_prompt", { session: id, at, text: question, mentions, thinking: thinkingToSend(id, false), model: modelToSend(id, false), onEvent: follow(id, fresh) }).catch((error: unknown) => { refused = true; throw error; }));
  // The server can refuse to drop the turn, as for one that came with a shared chat: what it
  // still has comes back, with the reason under the prompt.
  if (refused && S.session === id && S.view === "chat") await refreshSession(id);
}

// ---------- Editing a sent prompt ----------

/// Whether chat `id` answers or waits on a card, so its prompts stay as they are.
const locked = (id: string) => !!(live.get(id)?.run || live.get(id)?.approval);

/// Sends `text` in place of the prompt of `turn`: the server drops that
/// prompt and every turn after it, then it goes out with the pictures and
/// files the old one carried. Throws, with the chat as it was, when a file
/// cannot be read or the server does not drop the turns.
export async function resendEdited(turn: Turn, text: string): Promise<void> {
  const id = S.session, owner = turn.body;
  if (!id || !shownTurn(turn)) throw new Error("This message is no longer in the chat.");
  await stopping.get(id);
  if (locked(id)) throw new Error(EDIT_LOCKED);

  const at = await promptTime(id, turn);
  // Read first: the server deletes them with the prompt.
  const prompt = await withAttachments(id, turn, at, text);
  if (locked(id)) throw new Error(EDIT_LOCKED);

  const gone = turnsFrom(turn);
  if (at !== null) await invoke("delete_turns_from", { session: id, timestamp: at });
  dropTurns(owner, gone);

  if (S.session === id && S.view === "chat" && body() === owner && !locked(id)) {
    void sendPrompt(prompt);
    return;
  }

  // The user left the chat, or opened it again, meanwhile.
  if (S.session === id && S.view === "chat") await refreshSession(id);
  queueIn(id, prompt);
}

/// The server's time for the prompt of `turn`, `null` when it never kept it.
async function promptTime(id: string, turn: Turn): Promise<number | null> {
  const known = turnState(turn).messageAt;
  if (known !== null) return known;

  const saved = await invoke<{ at: number; text: string }[]>("saved_prompts", { id });
  const prompts = turnsOf(turn.body).filter(other => turnState(other).user);
  const shown = prompts.map(other => ({ at: turnState(other).messageAt, text: askText(other) }));
  return savedAt(saved, shown, prompts.indexOf(turn));
}

/// `text` with the pictures and files of `turn`'s prompt, sent at `at`.
async function withAttachments(id: string, turn: Turn, at: number | null, text: string): Promise<QueuedPrompt> {
  const { pictures, files } = viewOf(turn);
  const kept = at === null ? null : await invoke<{ message: number; files: AskFile[] }[]>("session_files", { id });
  const sent = kept?.find(({ message }) => message === at)?.files ?? files ?? [];

  const [pics, uploads] = await Promise.all([
    Promise.all((pictures ?? []).map(pictureUrl)),
    Promise.all(sent.map(attachment)),
  ]);
  return { text, pics, files: uploads };
}

async function pictureUrl(image: PicRef): Promise<string> {
  const url = "url" in image ? image.url : await loadPic(image.id, image.mime);
  if (!url) throw new Error("A picture of this message could not be loaded, so nothing was changed.");
  return url;
}

async function attachment(file: AskFile | Attachment): Promise<Attachment> {
  if ("data" in file) return file;
  const { id, name, mime, size } = file;
  if (!id) throw new Error(`${name} could not be loaded, so nothing was changed.`);
  return { name, mime, size, data: await invoke<string>("file_data", { id, name, mime }) };
}
