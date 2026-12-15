import { turnState } from "./turn-state.ts";
import { replyHtml } from "./turn-steps-state.ts";
import { dropFrom, setView, turnsOf, type Turn } from "./transcript.ts";
import { askText, newTurn } from "./turns.ts";
import { scrollDown } from "./chat.ts";
import { follow, runTurn, startRun } from "./runs.ts";
import { here, S, stopping } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { invoke } from "../ui/tauri.ts";

// ---------- Reply actions ----------

/// "Stopped" under a reply the user or another device stopped, or `said`
/// for one a server restart cut off, with Retry, which sends the prompt
/// again, for a prompt sent from this chat.
export function stoppedRow(turn: Turn, said = "Stopped") {
  setView(turn, { stopped: { message: said, retry: turnState(turn).user ? () => void rerun(turn) : null } });
}

/// Copy and Rerun under a finished reply, then the agent that answered it
/// when there was one.
export function replyActs(turn: Turn) {
  const copy = !!replyText(replyHtml(turnState(turn).steps));
  const rerunnable = !!turnState(turn).user, agent = turnState(turn).agent ?? null;
  setView(turn, { actions: copy || rerunnable || agent ? { copy, rerun: rerunnable ? () => void rerun(turn) : null, agent } : null });
}

/// The words of a reply's markup, as the reader sees them.
function replyText(html: string | null) {
  if (!html) return "";
  const markup = document.createElement("template");
  markup.innerHTML = html;
  return markup.content.textContent?.trim() ?? "";
}

/// Sends `turn`'s prompt again, dropping it and the turns after it first.
/// The server picks the model, as for any prompt.
export async function rerun(turn: Turn) {
  const id = S.session, busy = here();
  if (!id || busy?.run || busy?.approval) return;
  const index = turnsOf(turn.body).filter(t => turnState(t).user).indexOf(turn);
  if (index < 0) return;
  const question = askText(turn);
  dropFrom(turn);
  const fresh = newTurn(question);
  turnState(fresh).user = true;
  startRun(id, fresh, null);
  refreshHints();
  scrollDown();
  await stopping.get(id);
  await runTurn(id, fresh, invoke("rerun_prompt", { session: id, index, onEvent: follow(id, fresh) }));
}
