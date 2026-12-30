import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { $$, S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { openRecent } from "../chat/chat.ts";
import { arrowKey, clampSel, confirmKey, type ListState, loadList } from "./memories.ts";
import { ICON } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { confirmSheet, openMenu } from "../ui/menu.ts";
import { cachedBots, loadBotsCache } from "./bots.ts";
import { dateValue, routineFields, scheduleOf, type Repeat, type ScheduleFields } from "./schedule-state.ts";

export { CRON_DAYS, DAY_FULL, DAY_NAMES, clock, dateValue, describeDay, pad2, routineFields, routineWhen, type Repeat } from "./schedule-state.ts";

// ---------- Routines ----------

/// A routine as `list_crons` sends it.
export interface Cron {
  id: string;
  label: string;
  prompt: string;
  /// RFC 3339 for a one-off, `arrive:` or `leave:` for a place, `event:` for an app event, else cron.
  schedule: string;
  enabled: boolean;
  created_at: string;
  run_once: boolean;
  last_run_at: string | null;
  next_run_at: string | null;
  chat_id: string | null;
  bot_id?: string | null;
  fresh_thread?: boolean;
}

type RoutineMode = "list" | "actions" | "delete";
export type RoutineAction = RoutineMode | "new" | "grants" | "open" | "edit" | "toggle" | "delete-yes" | "run";

export const R: ListState<Cron> & { mode: RoutineMode; running: readonly string[] } = { list: [], sel: 0, mode: "list", error: "", loaded: false, running: [] };

/// Whether `routine` cannot run now: its chat has a run going on, and a chat takes one at a time.
export const isRunning = (routine: Pick<Cron, "chat_id">, running: readonly string[]) =>
  routine.chat_id !== null && running.includes(routine.chat_id);

/// The chats with a run going on, from any device; empty from a server too old to say.
const activeRuns = () => invoke<string[] | null>("active_runs").then(runs => runs ?? [], (): string[] => []);

/// Counts reads so an older answer arriving late is dropped.
let runningReads = 0;

export async function loadRunning() {
  const read = ++runningReads;
  const runs = await activeRuns();
  if (read !== runningReads) return;
  R.running = runs;
  if (S.view === "routines") drawRoutines();
}

/// The routine form, new or editing `edit`.
export interface RoutineForm extends ScheduleFields {
  edit: Cron | null;
  label: string;
  prompt: string;
  botId: string | null;
  thread: { kind: "fresh" } | { kind: "existing"; chat: string } | null;
  /// "prompt" when the prompt is missing, else what to show.
  error: string;
  busy: boolean;
  /// Asking the server for a name for the routine being edited.
  suggest: SuggestState;
  /// Bumped when the name is filled in for the user, so the field shows it.
  labelKey: number;
}

/// A "Suggest a name" request: none, waiting, or why it failed.
export type SuggestState = { kind: "idle" } | { kind: "busy" } | { kind: "failed"; message: string };

const IDLE: SuggestState = { kind: "idle" };
export const NR: RoutineForm = { edit: null, label: "", prompt: "", repeat: "day", days: [1], time: "08:00", date: "", cron: "", botId: null, thread: null, error: "", busy: false, suggest: IDLE, labelKey: 0 };
/// Called when editing finishes or cancels; null returns to Routines.
let formDone: (() => void) | null = null;

/// What Routines opens on: the form for a new one, the grants, or one routine's row once the list is read.
export type RoutineAsk = { kind: "new" } | { kind: "grants" } | { kind: "row"; id: string };
let asked: RoutineAsk | null = null;
export function askRoutines(ask: RoutineAsk) { asked = ask; }

export function renderRoutines() {
  if (asked !== null && asked.kind !== "row") {
    const { kind } = asked;
    asked = null;
    return kind === "new" ? renderRoutineNew() : renderGrants();
  }

  S.view = "routines";
  Object.assign(R, { mode: "list", error: "" });
  drawRoutines();
  loadRoutines();
}

export async function loadRoutines() {
  // The header's Grants count; a failure leaves it out.
  invoke<Grant[]>("list_grants").then(list => { GR.list = list; GR.loaded = true; if (S.view === "routines") drawRoutines(); }).catch(() => {});
  void loadBotsCache().then(() => { if (S.view === "routines") drawRoutines(); });
  void loadRunning();
  await loadList(R, "list_crons");
  R.list = R.list.map(c => ({ ...c, chat_id: c.chat_id ?? null, bot_id: c.bot_id ?? null }));
  const row = asked?.kind === "row" ? asked.id : null, found = R.list.findIndex(c => c.id === row);
  asked = null;
  if (found >= 0) R.sel = found;
  if (S.view === "routines") drawRoutines();
}

let routineRoot: BarPageSlot | null = null;
const routinePage = () => routineRoot ??= openBarPage(() => { routineRoot = null; });

export function drawRoutines() {
  clampSel(R);
  const on = R.list.filter(c => c.enabled).length, off = R.list.length - on;
  const sum = !R.loaded ? "" : !R.list.length ? "Nothing scheduled" : [on && `${on} on`, off && `${off} paused`].filter(Boolean).join(", ");
  const keys = R.loaded && !R.list.length ? [["⌘N", "new routine"], ["esc", "back"]] : R.mode === "actions"
    ? [["⌘E", "edit"], ["tab", "hide actions"], ["esc", "back"]] : [["↑↓", "move"], [ICON.ret, "open chat"], ["space", "on or off"], ["tab", "actions"], ["⌘N", "new routine"], ["⌘G", "grants"], ["esc", "back"]];
  const root = routinePage();
  flushSync(() => root.show({ view: "routines", props: { list: R.list, running: R.running, bots: cachedBots(), selected: R.sel, mode: R.mode, loaded: R.loaded, error: R.error, summary: sum, grants: GR.list.length, hints: hintModel(keys),
    act: routineAct, pick: pickRoutine, menu: routineMenu } }));
}

/// A routine row's right-click menu: what its buttons do. Delete asks first.
function routineMenu(e: MouseEvent, index: number) {
  R.sel = index;
  const c = R.list[R.sel];
  if (!c) return;
  openMenu(e, c.label, [
    { label: "Open chat", on: () => void routineAction("open") },
    isRunning(c, R.running)
      ? { label: "Running…", disabled: true, on: () => {} }
      : { label: "Run now", on: () => void routineAction("run") },
    { label: "Edit", on: () => void routineAction("edit") },
    { label: c.enabled ? "Pause" : "Resume", on: () => void routineAction("toggle") },
    {
      label: "Delete…",
      warn: true,
      on: () => confirmSheet({
        title: `Delete ${c.label}?`,
        text: "The routine stops running.",
        action: "Delete",
        run: () => routineAction("delete-yes"),
      }),
    },
  ]);
}

/// A button of the list: one on a row acts on that row.
function routineAct(a: RoutineAction, index: number | null) {
  if (index !== null) R.sel = index;
  void routineAction(a);
}

/// A click on a row opens the routine's dedicated chat.
function pickRoutine(index: number) {
  if (R.mode === "delete") return;
  R.sel = index;
  void routineAction("open");
}

export async function routineAction(a: RoutineAction) {
  const c = R.list[R.sel];
  if (a === "new") return renderRoutineNew();
  if (a === "grants") return renderGrants();
  if (a === "edit") return c && renderRoutineEdit(c);

  if (a === "list" || a === "actions" || a === "delete") {
    if (!c && a !== "list") return;
    R.mode = a;
    return drawRoutines();
  }

  if (!c) return;

  try {
    if (a === "toggle") {
      c.enabled = await invoke<boolean>("toggle_cron", { id: c.id });
    } else if (a === "delete-yes") {
      await invoke("delete_cron", { id: c.id });
      R.list = R.list.filter(x => x.id !== c.id);
    } else if (a === "open") {
      const session = await invoke<string>("open_cron_chat", { id: c.id });
      c.chat_id = session;
      return openRecent(session);
    } else if (a === "run") {
      if (isRunning(c, R.running)) return;

      const session = await invoke<string>("run_cron", { id: c.id });
      c.chat_id = session;
      return openRecent(session);
    }

    R.error = "";
  } catch (e) {
    R.error = String(e);
  }

  R.mode = "list";
  if (S.view === "routines") drawRoutines();
}

export function routineKeys(e: KeyboardEvent, cmd: boolean) {
  if (R.mode === "delete") return confirmKey(e, () => routineAction("delete-yes"));
  if (arrowKey(e, R)) { R.mode = "list"; return drawRoutines(); }
  if (e.key === "Tab" && R.list.length) { e.preventDefault(); return routineAction(R.mode === "actions" ? "list" : "actions"); }
  if (e.key === " " && R.mode === "list" && R.list.length) { e.preventDefault(); return routineAction("toggle"); }
  if (cmd && e.key === "Backspace" && R.list.length) { e.preventDefault(); return routineAction("delete"); }
  if (e.key === "Enter" && R.list.length) {
    e.preventDefault();
    return routineAction(R.mode === "actions" ? "run" : "open");
  }
}

/// The schedule the form describes, or "" when it is not complete.
export const routineSchedule = () => scheduleOf(NR);

/// Opens the form on `edit`, or empty for a new routine.
export function renderRoutineNew(edit: Cron | null = null, fields: Partial<RoutineForm> = {}, onDone: (() => void) | null = null) {
  S.view = "rnew";
  formDone = onDone;
  Object.assign(NR, { edit, label: "", prompt: "", repeat: "day", days: [1], time: "08:00", cron: "", botId: null, thread: null, error: "", busy: false, suggest: IDLE, date: dateValue(new Date()) }, fields);
  drawRoutineNew();
  void loadBotsCache().then(() => { if (S.view === "rnew") drawRoutineNew(); });
  $$("#nrlabel").focus();
}

/// Edits routine `c`'s name and schedule. What it does stays as it is.
export function renderRoutineEdit(c: Cron, onDone: (() => void) | null = null) {
  renderRoutineNew(c, { label: c.label, prompt: c.prompt, botId: c.bot_id ?? null, ...routineFields(c.schedule) }, onDone);
}

/// Leaves the routine editor, returning to where it was opened from.
export function cancelRoutineForm() {
  const done = formDone;
  formDone = null;
  if (done) done();
  else renderRoutines();
}

export function drawRoutineNew() {
  const go = NR.edit ? "Save" : "Create";
  const root = routinePage();
  flushSync(() => root.show({ view: "routine-editor", props: {
    threads: S.cache.filter(chat => NR.botId && !chat.archived && chat.bot_id === NR.botId),
    form: NR, bots: cachedBots(), hints: hintModel([["tab", "next field"], [`⌘${ICON.ret}`, go.toLowerCase()], ["esc", "cancel"]]),
    input: (key: "label" | "prompt" | "time" | "date" | "cron", value: string) => { NR[key] = value; if (key === "cron") drawRoutineNew(); },
    bot: (botId: string | null) => { NR.botId = botId; NR.thread = null; drawRoutineNew(); },
    thread: (value: string) => {
      NR.thread = !value ? null : value === "fresh" ? { kind: "fresh" } : { kind: "existing", chat: value };
      drawRoutineNew();
    },
    repeat: (repeat: Repeat) => { NR.repeat = repeat; drawRoutineNew(); },
    day: (d: number) => { NR.days = NR.days.includes(d) ? NR.days.filter(x => x !== d) : [...NR.days, d]; drawRoutineNew(); },
    suggest: () => void suggestRoutineName(),
    go: () => void createRoutine(), cancel: () => cancelRoutineForm(),
  } }));
}

/// Why the form's schedule is not complete.
const scheduleMissing = () => NR.repeat === "week" ? "Pick at least one day" : "Set when it runs";

/// Sends `call` for the form, then leaves the editor, or shows it again with
/// the error.
async function submitForm(call: Promise<unknown>) {
  try {
    await call;
    if (S.view === "rnew") cancelRoutineForm();
  } catch (e) {
    NR.error = String(e);
    NR.busy = false;
    if (S.view === "rnew") drawRoutineNew();
  }
}

export async function createRoutine() {
  if (NR.busy) return;
  if (NR.edit) return saveRoutine();
  const prompt = NR.prompt.trim(), schedule = routineSchedule();
  NR.error = !prompt ? "prompt" : !schedule ? scheduleMissing() : "";
  if (NR.error) return drawRoutineNew();
  NR.busy = true;
  return submitForm(invoke("create_cron", { label: NR.label.trim() || prompt.slice(0, 40), prompt, schedule, thread: NR.thread, botId: NR.botId }));
}

/// Asks the server for a name for the routine being edited and puts it in
/// the Name field. Saving keeps it as the user's name.
export async function suggestRoutineName() {
  const edit = NR.edit;
  if (!edit || NR.suggest.kind === "busy") return;
  NR.suggest = { kind: "busy" };
  if (S.view === "rnew") drawRoutineNew();
  try {
    const name = await invoke<string>("suggest_cron_name", { id: edit.id });
    // The form moved on to another routine meanwhile.
    if (NR.edit !== edit) return;
    Object.assign(NR, { label: name, labelKey: NR.labelKey + 1, suggest: IDLE });
  } catch (e) {
    if (NR.edit !== edit) return;
    NR.suggest = { kind: "failed", message: String(e) };
  }
  if (S.view === "rnew") drawRoutineNew();
}

/// Whether two schedules are the same, a one-off in the same minute
/// written another way included.
export function sameSchedule(a: string, b: string) {
  if (a === b) return true;
  const iso = /^\d{4}-\d\d-\d\dT/;
  // The form keeps minutes only.
  const minute = (s: string) => Math.floor(new Date(s).getTime() / 60000);
  return iso.test(a) && iso.test(b) && minute(a) === minute(b);
}

/// Saves the name and schedule of the routine being edited, sending only
/// what changed.
export async function saveRoutine() {
  const c = NR.edit!;
  const schedule = NR.repeat === "place" ? c.schedule : routineSchedule();
  NR.error = !schedule ? scheduleMissing() : "";
  if (NR.error) return drawRoutineNew();
  const label = NR.label.trim();
  const prevBot = c.bot_id ?? null;
  const botChanged = NR.botId !== prevBot;
  const changed = {
    label: label && label !== c.label ? label : null,
    schedule: sameSchedule(schedule, c.schedule) ? null : schedule,
    thread: NR.thread,
    botId: botChanged || NR.thread ? NR.botId : null,
    clearBot: botChanged && NR.botId === null,
  };
  if (changed.label == null && changed.schedule == null && !botChanged && !NR.thread) return cancelRoutineForm();
  NR.busy = true;
  return submitForm(invoke("update_cron", { id: c.id, ...changed }));
}

// ---------- Routine grants ----------

/// What a routine may do without asking (ListGrants). Times are in
/// milliseconds since the epoch.
export interface Grant {
  id: string;
  routine_id: string;
  /// The routine's label, or its prompt when it has none.
  routine: string;
  app: string;
  action: string;
  fields: { label: string; value: string }[];
  per_run: number;
  expires_at: number;
  created_at: number;
  last_used_at: number | null;
}

type GrantMode = "list" | "confirm";
export const GR: ListState<Grant> & { mode: GrantMode } = { list: [], sel: 0, mode: "list", error: "", loaded: false };

/// "40 min", "5 h" or "6 d".
export function span(ms: number) {
  const min = Math.max(1, Math.round(Math.abs(ms) / 60000));
  return min < 60 ? `${min} min` : min < 48 * 60 ? `${Math.round(min / 60)} h` : `${Math.round(min / 1440)} d`;
}

export function renderGrants() {
  S.view = "grants";
  Object.assign(GR, { sel: 0, mode: "list", error: "" });
  drawGrants();
  loadGrants();
}

export async function loadGrants() {
  await loadList(GR, "list_grants");
  if (S.view === "grants") drawGrants();
  else if (S.view === "routines") drawRoutines();
}

export function drawGrants() {
  clampSel(GR);
  const keys = GR.loaded && !GR.list.length ? [["esc", "back"]] : GR.mode === "confirm"
    ? [[ICON.ret, "revoke"], ["esc", "cancel"]] : [["↑↓", "move"], ["⌘⌫", "revoke"], ["esc", "back"]];
  const root = routinePage();
  flushSync(() => root.show({ view: "grants", props: { list: GR.list, selected: GR.sel, mode: GR.mode, loaded: GR.loaded, error: GR.error, hints: hintModel(keys),
    pick: pickGrant, act: (a: GrantAction, index: number) => { pickGrant(index, false); void grantAction(a); } } }));
}

/// A click on grant `index`. While a confirm row shows, it stays the grant Enter revokes.
export function pickGrant(index: number, draw = true) {
  if (GR.mode !== "list") return;
  GR.sel = index;
  if (draw) drawGrants();
}

export type GrantAction = "list" | "revoke" | "revoke-yes";

export async function grantAction(a: GrantAction) {
  const g = GR.list[GR.sel];
  if (!g) return;

  if (a === "list" || a === "revoke") {
    GR.mode = a === "revoke" ? "confirm" : "list";
    return drawGrants();
  }

  if (a !== "revoke-yes") return;

  try {
    await invoke("revoke_grant", { id: g.id });
    GR.list = GR.list.filter(x => x.id !== g.id);
    GR.error = "";
  } catch (e) {
    GR.error = String(e);
  }

  GR.mode = "list";
  if (S.view === "grants") drawGrants();
}

export function grantKeys(e: KeyboardEvent, cmd: boolean) {
  if (GR.mode === "confirm") return confirmKey(e, () => grantAction("revoke-yes"));
  if (arrowKey(e, GR)) return drawGrants();
  if (cmd && e.key === "Backspace" && GR.list.length) { e.preventDefault(); return grantAction("revoke"); }
}
