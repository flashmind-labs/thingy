import { turnState } from "./turn-state.ts";
import { replyHtml } from "./turn-steps-state.ts";
import { dropFrom, setView, viewOf, type StoppedView, type Turn } from "./transcript.ts";
import { askText, newTurn } from "./turns.ts";
import { scrollDown } from "./chat.ts";
import { follow, runTurn, startRun } from "./runs.ts";
import { here, S, stopping } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { invoke } from "../ui/tauri.ts";
import { modelToSend } from "./model.ts";
import { thinkingToSend } from "./thinking.ts";

// ---------- Reply actions ----------

/// The stopped row view for `turn`, bound to `turn` itself so Retry drops it.
export function stoppedView(turn: Turn, said = "Stopped"): StoppedView {
  return { message: said, retry: turnState(turn).user ? () => void rerun(turn) : null };
}

/// "Stopped" under a reply the user or another device stopped, or `said`
/// for one a server restart cut off, with Retry, which sends the prompt
/// again, for a prompt sent from this chat.
export function stoppedRow(turn: Turn, said = "Stopped") {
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
export async function rerun(turn: Turn) {
  const id = S.session, busy = here();
  if (!id || busy?.run || busy?.approval) return;
  const at = turnState(turn).messageAt, question = askText(turn);
  dropFrom(turn);
  const fresh = newTurn(question);
  turnState(fresh).user = true;
  startRun(id, fresh, null);
  refreshHints();
  scrollDown();
  await stopping.get(id);
  await runTurn(id, fresh, invoke("rerun_prompt", { session: id, at, text: question, thinking: thinkingToSend(id, false), model: modelToSend(id, false), onEvent: follow(id, fresh) }));
}
