import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { $$, S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { openRecent } from "../chat/chat.ts";
import { arrowKey, clampSel, confirmKey, dayMonth, type ListState, loadList } from "./memories.ts";
import { ICON } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { confirmSheet, openMenu } from "../ui/menu.ts";
import { dayDiff } from "../ui/format.ts";
import { cachedBots, loadBotsCache } from "./bots.ts";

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

/// How the form repeats a routine; place is a routine a place starts, which
/// the form leaves as it is.
export type Repeat = "day" | "weekdays" | "week" | "hour" | "once" | "cron" | "place";

/// The routine form, new or editing `edit`.
export interface RoutineForm {
  edit: Cron | null;
  label: string;
  prompt: string;
  repeat: Repeat;
  /// Cron day numbers, Sunday 0.
  days: number[];
  /// `HH:MM`, and `YYYY-MM-DD` for a one-off.
  time: string;
  date: string;
  cron: string;
  botId: string | null;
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
export const NR: RoutineForm = { edit: null, label: "", prompt: "", repeat: "day", days: [1], time: "08:00", date: "", cron: "", botId: null, error: "", busy: false, suggest: IDLE, labelKey: 0 };
/// Called when editing finishes or cancels; null returns to Routines.
let formDone: (() => void) | null = null;
export const CRON_DAYS = [1, 2, 3, 4, 5, 6, 0];
export const DAY_NAMES = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
export const DAY_FULL = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

export const clock = (h: number, m: number) => `${h}:${String(m).padStart(2, "0")}`;
export const pad2 = (n: number | string) => String(n).padStart(2, "0");
export const dateValue = (d: Date) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;

/// "today 9:00", "tomorrow 9:00", "Mon 9:00" or, further out, "12 Oct 9:00".
export function describeDay(at: Date) {
  const ahead = dayDiff(new Date(), at);
  const label = ahead === 0 ? "today" : ahead === 1 ? "tomorrow" : ahead > 1 && ahead < 7 ? DAY_NAMES[at.getDay()] : dayMonth(at);
  return `${label} ${clock(at.getHours(), at.getMinutes())}`;
}

/// The five fields of `s` when it is a cron at a set minute on any day of
/// any month, the only shapes the form writes; else null.
function cronParts(s: string) {
  const p = s.trim().split(/\s+/);
  return p.length !== 5 || p[2] !== "*" || p[3] !== "*" || !/^\d+$/.test(p[0]) ? null : p;
}

const PLACE_LIMIT: Record<string, string> = { daily: " · once a day at most", once: " · next time only" };

/// What starts a routine with an `event:<topic>` schedule.
const EVENT_WHEN: Record<string, string> = {
  mail: "On new mail",
  calendar_changes: "On a calendar change",
  calendar_upcoming: "Before a calendar event",
  github_reviews: "On a GitHub review request",
  github_mentions: "On a GitHub mention",
  github_assigned: "On a GitHub assignment",
  github_pull_requests: "On pull request activity",
  github_ci: "On a failed GitHub build",
  github_activity: "On GitHub comments",
  github_other: "On other GitHub activity",
  webhooks: "On a webhook",
};

/// Reads the cron shapes the form writes as words, the same as the phone. Anything else shows as written.
export function routineWhen(s: string) {
  const place = /^(arrive|leave):[^:]+(?::(daily|once))?$/.exec(s);
  if (place) return (place[1] === "arrive" ? "When you arrive at a saved place" : "When you leave a saved place")
    + (PLACE_LIMIT[place[2]] ?? "");

  const topic = /^event:(.+)$/.exec(s);
  if (topic) return EVENT_WHEN[topic[1]] ?? "On an app event";

  if (/^\d{4}-\d\d-\d\dT/.test(s)) {
    const at = new Date(s);
    if (!isNaN(at.getTime())) return "Once, " + describeDay(at);
  }

  const p = cronParts(s);
  if (!p) return s;
  const min = Number(p[0]), days = p[4];
  if (p[1] === "*" && days === "*") return min ? `Every hour at :${pad2(min)}` : "Every hour";
  if (!/^\d+$/.test(p[1])) return s;
  const at = clock(Number(p[1]), min);
  if (days === "*") return `Every day at ${at}`;
  if (days === "1-5") return `Weekdays at ${at}`;
  if (/^[0-6]$/.test(days)) return `Every ${DAY_FULL[Number(days)]} at ${at}`;
  if (/^[0-6](,[0-6])*$/.test(days)) return days.split(",").map(d => DAY_NAMES[Number(d)]).join(", ") + ` at ${at}`;
  return s;
}

export function renderRoutines() {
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
export function routineSchedule() {
  if (NR.repeat === "cron") return NR.cron.trim();
  const [h, m] = NR.time.split(":").map(Number);
  if (isNaN(h) || isNaN(m)) return "";
  if (NR.repeat === "hour") return `${m} * * * *`;
  if (NR.repeat === "day") return `${m} ${h} * * *`;
  if (NR.repeat === "weekdays") return `${m} ${h} * * 1-5`;

  if (NR.repeat === "week") {
    const days = CRON_DAYS.filter(d => NR.days.includes(d));
    return days.length ? `${m} ${h} * * ${days.join(",")}` : "";
  }

  if (!NR.date) return "";
  const at = new Date(`${NR.date}T${NR.time}`);
  return isNaN(at.getTime()) ? "" : at.toISOString();
}

/// Opens the form on `edit`, or empty for a new routine.
export function renderRoutineNew(edit: Cron | null = null, fields: Partial<RoutineForm> = {}, onDone: (() => void) | null = null) {
  S.view = "rnew";
  formDone = onDone;
  Object.assign(NR, { edit, label: "", prompt: "", repeat: "day", days: [1], time: "08:00", cron: "", botId: null, error: "", busy: false, suggest: IDLE, date: dateValue(new Date()) }, fields);
  drawRoutineNew();
  void loadBotsCache().then(() => { if (S.view === "rnew") drawRoutineNew(); });
  $$("#nrlabel").focus();
}

/// The form fields for `schedule`, the shapes routineSchedule writes read
/// back. A place trigger stays as it is, anything else shows as cron.
export function routineFields(schedule: string): Partial<RoutineForm> {
  if (/^(arrive|leave|event):/.test(schedule)) return { repeat: "place" };

  if (/^\d{4}-\d\d-\d\dT/.test(schedule)) {
    const at = new Date(schedule);
    if (!isNaN(at.getTime())) return { repeat: "once", date: dateValue(at), time: `${pad2(at.getHours())}:${pad2(at.getMinutes())}` };
  }

  const p = cronParts(schedule);
  const cron: Partial<RoutineForm> = { repeat: "cron", cron: schedule };
  if (!p) return cron;
  if (p[1] === "*") return p[4] === "*" ? { repeat: "hour", time: `00:${pad2(p[0])}` } : cron;
  if (!/^\d+$/.test(p[1])) return cron;
  const time = `${pad2(p[1])}:${pad2(p[0])}`;
  if (p[4] === "*") return { repeat: "day", time };
  if (p[4] === "1-5") return { repeat: "weekdays", time };
  if (/^[0-6](,[0-6])*$/.test(p[4])) return { repeat: "week", time, days: p[4].split(",").map(Number) };
  return cron;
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
    form: NR, bots: cachedBots(), hints: hintModel([["tab", "next field"], [`⌘${ICON.ret}`, go.toLowerCase()], ["esc", "cancel"]]),
    input: (key: "label" | "prompt" | "time" | "date" | "cron", value: string) => { NR[key] = value; if (key === "cron") drawRoutineNew(); },
    bot: (botId: string | null) => { NR.botId = botId; drawRoutineNew(); },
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
  return submitForm(invoke("create_cron", { label: NR.label.trim() || prompt.slice(0, 40), prompt, schedule, botId: NR.botId }));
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
    botId: botChanged ? NR.botId : null,
    clearBot: botChanged && NR.botId === null,
  };
  if (changed.label == null && changed.schedule == null && !botChanged) return cancelRoutineForm();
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
