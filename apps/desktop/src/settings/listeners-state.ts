// Settings > Listeners: what the server says of each, the form as typed, and the requests
// it makes. Secrets are only ever named here.

export type SourceKind = "tractive" | "http" | "websocket" | "mqtt";
export type Signal = "low_battery" | "charging" | "tracker_state" | "power_saving_zone";
export type StreamFormat = "json_lines" | "server_sent_events";
export type Method = "get" | "post";
export type Op = "equals" | "not_equals" | "contains" | "at_least" | "at_most";

export type Auth =
  | { bearer: { secret: string } }
  | { basic: { username: string; secret: string } }
  | { header: { name: string; secret: string } }
  | { query: { name: string; secret: string } };

export type ListenerSource =
  | { tractive: { email_secret: string; password_secret: string; signals: Signal[] } }
  | { http: { url: string; method: Method; format: StreamFormat; auth: Auth | null } }
  | { websocket: { url: string; auth: Auth | null; send: string[] } }
  | { mqtt: { host: string; port: number; topic: string; login: { username: string; password_secret: string } | null } };

export type RuleValue = string | number | boolean;

export interface ListenerRules {
  filter: { field: string; op: Op; value: RuleValue }[];
  on_change: { fields: string[]; per: string | null } | null;
  id_field: string | null;
  include: string[];
}

/// The routine a listener starts: one there is, or a new one with this task.
export type ListenerStarts = { routine: { id: string } } | { task: { task: string } };

export type ListenerState = "off" | "routine_off" | "connecting" | "connected" | "retrying" | "needs_user" | "unknown";

export interface Listener {
  id: string;
  name: string;
  source: ListenerSource;
  rules: ListenerRules;
  routine_id: string;
  enabled: boolean;
  state: ListenerState;
  /// Why it is not connected, when the server says.
  why: string | null;
  /// How often it may start its routine in an hour, and how often it did in the last one.
  wakes_per_hour: number;
  wakes_used: number;
  /// Its events held back until it may start its routine again.
  waiting: number;
  last_event_at: number | null;
}

/// A routine that listeners can start.
export interface ListenerRoutine {
  id: string;
  label: string;
  enabled: boolean;
}

export type AuthKind = "none" | "bearer" | "basic" | "header" | "query";

export interface ConditionDraft {
  /// Names its row while the form is open.
  key: number;
  field: string;
  op: Op;
  value: string;
}

/// The add and edit forms as typed. It keeps the fields of every kind of source, so picking
/// another and coming back loses nothing.
export interface ListenerDraft {
  name: string;
  kind: SourceKind;
  email_secret: string;
  password_secret: string;
  signals: readonly Signal[];
  url: string;
  method: Method;
  format: StreamFormat;
  auth: AuthKind;
  /// The user name, header or query parameter `auth` takes.
  auth_name: string;
  auth_secret: string;
  /// The messages to send, one on each line.
  send: string;
  host: string;
  port: string;
  topic: string;
  username: string;
  login_secret: string;
  conditions: readonly ConditionDraft[];
  /// JSON pointers, with commas between.
  watch: string;
  per: string;
  id_field: string;
  include: string;
  /// The routine's id, or null for a new one that does `task`.
  routine: string | null;
  task: string;
  wakes: string;
}

export type ListenerField =
  | "name" | "email_secret" | "password_secret" | "signals" | "url" | "auth_name" | "auth_secret" | "host" | "port" | "topic"
  | "send" | "username" | "login_secret" | "conditions" | "watch" | "per" | "id_field" | "include" | "task" | "wakes";

export interface ListenerError {
  field: ListenerField | "form";
  message: string;
}

/// What `create_listener` takes.
export interface CreateListenerRequest {
  name: string;
  source: ListenerSource;
  rules: ListenerRules;
  starts: ListenerStarts;
  wakesPerHour: number;
}

/// What `update_listener` takes; null keeps that part.
export interface UpdateListenerRequest {
  id: string;
  name: string | null;
  source: ListenerSource | null;
  rules: ListenerRules | null;
  starts: ListenerStarts | null;
  enabled: boolean | null;
  wakesPerHour: number | null;
}

export type Checked<T> =
  | { kind: "send"; request: T }
  | { kind: "unchanged" }
  | { kind: "invalid"; error: ListenerError };

export const SIGNALS: readonly (readonly [Signal, string])[] = [
  ["low_battery", "Low battery"], ["charging", "Charging"], ["tracker_state", "Tracker state"], ["power_saving_zone", "Power saving zone"],
];

export const OPS: readonly (readonly [Op, string])[] = [
  ["equals", "is"], ["not_equals", "is not"], ["contains", "contains"], ["at_least", "is at least"], ["at_most", "is at most"],
];

const NO_RULES: ListenerRules = { filter: [], on_change: null, id_field: null, include: [] };
const MQTTS_PORT = "8883";
const MAX_WAKES = 60;
const MAX_SENT = 10;
const MAX_MESSAGE = 2000;

export const EMPTY: ListenerDraft = {
  name: "", kind: "http", email_secret: "", password_secret: "", signals: ["low_battery"],
  url: "", method: "get", format: "json_lines", auth: "none", auth_name: "", auth_secret: "", send: "",
  host: "", port: MQTTS_PORT, topic: "", username: "", login_secret: "",
  conditions: [], watch: "", per: "", id_field: "", include: "", routine: null, task: "", wakes: "6",
};

function authDraft(auth: Auth | null): Pick<ListenerDraft, "auth" | "auth_name" | "auth_secret"> {
  if (auth === null) return { auth: "none", auth_name: "", auth_secret: "" };
  if ("bearer" in auth) return { auth: "bearer", auth_name: "", auth_secret: auth.bearer.secret };
  if ("basic" in auth) return { auth: "basic", auth_name: auth.basic.username, auth_secret: auth.basic.secret };
  if ("header" in auth) return { auth: "header", auth_name: auth.header.name, auth_secret: auth.header.secret };
  return { auth: "query", auth_name: auth.query.name, auth_secret: auth.query.secret };
}

function sourceDraft(source: ListenerSource): Partial<ListenerDraft> {
  if ("tractive" in source) return { kind: "tractive", ...source.tractive };
  if ("http" in source) {
    const { url, method, format, auth } = source.http;
    return { kind: "http", url, method, format, ...authDraft(auth) };
  }
  if ("websocket" in source) {
    const { url, auth, send } = source.websocket;
    return { kind: "websocket", url, send: send.join("\n"), ...authDraft(auth) };
  }
  const { host, port, topic, login } = source.mqtt;
  return { kind: "mqtt", host, port: String(port), topic, username: login?.username ?? "", login_secret: login?.password_secret ?? "" };
}

/// A rule's value as typed: text that would read as something else is quoted.
function typedValue(value: RuleValue): string {
  if (typeof value !== "string") return String(value);
  return ruleValue(value) === value ? value : `"${value}"`;
}

/// What a typed value compares with: a number, true or false, or text, which quotes keep as it is.
function ruleValue(typed: string): RuleValue {
  const text = typed.trim();
  if (text === "true" || text === "false") return text === "true";
  if (/^-?\d+(\.\d+)?$/.test(text)) return Number(text);
  return /^".*"$/.test(text) ? text.slice(1, -1) : text;
}

export function draftOf(listener: Listener): ListenerDraft {
  const { filter, on_change, id_field, include } = listener.rules;
  return {
    ...EMPTY,
    name: listener.name,
    ...sourceDraft(listener.source),
    conditions: filter.map((condition, key) => ({ key, field: condition.field, op: condition.op, value: typedValue(condition.value) })),
    watch: on_change?.fields.join(", ") ?? "",
    per: on_change?.per ?? "",
    id_field: id_field ?? "",
    include: include.join(", "),
    routine: listener.routine_id,
    wakes: String(listener.wakes_per_hour),
  };
}

export function withCondition(draft: ListenerDraft): ListenerDraft {
  const key = Math.max(-1, ...draft.conditions.map(condition => condition.key)) + 1;
  return { ...draft, conditions: [...draft.conditions, { key, field: "", op: "equals", value: "" }] };
}

const pointers = (typed: string) => typed.split(",").map(field => field.trim()).filter(field => field !== "");
const messages = (typed: string) => typed.split("\n").map(message => message.trim()).filter(message => message !== "");
const isPointer = (field: string) => field.startsWith("/") && field.length <= 200;
const POINTER = "Write each field as a path, such as /device/state.";

/// The first mistake in what the kind of source needs, or null.
function sourceProblem(draft: ListenerDraft): ListenerError | null {
  const missing = (field: ListenerField, message: string): ListenerError | null => draft[field as keyof ListenerDraft] === "" ? { field, message } : null;
  const secret = "Pick a secret.";
  const address = (scheme: string): ListenerError | null =>
    draft.url.trim().startsWith(`${scheme}://`) ? null : { field: "url", message: `Enter an address that starts with ${scheme}://.` };
  const auth = () => {
    if (draft.auth === "none") return null;
    if (draft.auth !== "bearer" && draft.auth_name.trim() === "") return { field: "auth_name", message: "Enter a name." } satisfies ListenerError;
    return missing("auth_secret", secret);
  };

  switch (draft.kind) {
    case "tractive":
      return missing("email_secret", secret) ?? missing("password_secret", secret)
        ?? (draft.signals.length === 0 ? { field: "signals", message: "Pick at least one." } : null);
    case "http": return address("https") ?? auth();
    case "websocket": {
      const sent = messages(draft.send);
      if (sent.length > MAX_SENT) return address("wss") ?? auth() ?? { field: "send", message: `Send at most ${MAX_SENT} messages.` };
      return address("wss") ?? auth() ?? (sent.every(message => message.length <= MAX_MESSAGE) ? null : { field: "send", message: `A message can have at most ${MAX_MESSAGE} characters.` });
    }
    case "mqtt": {
      if (draft.host.trim() === "") return { field: "host", message: "Enter the broker's host name." };
      const port = Number(draft.port);
      if (!Number.isInteger(port) || port < 1 || port > 65535) return { field: "port", message: "Enter a port from 1 to 65535." };
      if (draft.topic.trim() === "") return { field: "topic", message: "Enter a topic." };
      if (draft.username.trim() !== "") return missing("login_secret", secret);
      return draft.login_secret === "" ? null : { field: "username", message: "Enter the user name for this secret." };
    }
  }
}

function rulesProblem(draft: ListenerDraft): ListenerError | null {
  if (draft.kind === "tractive") return null;

  for (const { field, op, value } of draft.conditions) {
    if (!isPointer(field.trim())) return { field: "conditions", message: POINTER };
    const compared = ruleValue(value);
    if (compared === "") return { field: "conditions", message: "Enter a value to compare with." };
    if ((op === "at_least" || op === "at_most") && typeof compared !== "number") return { field: "conditions", message: "At least and at most compare numbers." };
    if (op === "contains" && typeof compared !== "string") return { field: "conditions", message: "Contains compares text. Put quotes around a number." };
  }

  if (!pointers(draft.watch).every(isPointer)) return { field: "watch", message: POINTER };
  if (draft.watch.trim() !== "" && draft.per.trim() !== "" && !isPointer(draft.per.trim())) return { field: "per", message: POINTER };
  if (draft.id_field.trim() !== "" && !isPointer(draft.id_field.trim())) return { field: "id_field", message: POINTER };
  return pointers(draft.include).every(isPointer) ? null : { field: "include", message: POINTER };
}

/// The first mistake in a form, or null.
function draftProblem(draft: ListenerDraft): ListenerError | null {
  if (draft.name.trim() === "") return { field: "name", message: "Enter a name." };
  const problem = sourceProblem(draft) ?? rulesProblem(draft);
  if (problem !== null) return problem;
  if (draft.routine === null && draft.task.trim() === "") return { field: "task", message: "Say what Thingy should do." };
  const wakes = Number(draft.wakes);
  return Number.isInteger(wakes) && wakes >= 1 && wakes <= MAX_WAKES ? null : { field: "wakes", message: `Enter a number from 1 to ${MAX_WAKES}.` };
}

function authOf(draft: ListenerDraft): Auth | null {
  const name = draft.auth_name.trim(), secret = draft.auth_secret;
  switch (draft.auth) {
    case "none": return null;
    case "bearer": return { bearer: { secret } };
    case "basic": return { basic: { username: name, secret } };
    case "header": return { header: { name, secret } };
    case "query": return { query: { name, secret } };
  }
}

function sourceOf(draft: ListenerDraft): ListenerSource {
  switch (draft.kind) {
    case "tractive": return { tractive: { email_secret: draft.email_secret, password_secret: draft.password_secret, signals: SIGNALS.map(([signal]) => signal).filter(signal => draft.signals.includes(signal)) } };
    case "http": return { http: { url: draft.url.trim(), method: draft.method, format: draft.format, auth: authOf(draft) } };
    case "websocket": return { websocket: { url: draft.url.trim(), auth: authOf(draft), send: messages(draft.send) } };
    case "mqtt": return { mqtt: { host: draft.host.trim(), port: Number(draft.port), topic: draft.topic.trim(), login: draft.username.trim() === "" ? null : { username: draft.username.trim(), password_secret: draft.login_secret } } };
  }
}

function rulesOf(draft: ListenerDraft): ListenerRules {
  if (draft.kind === "tractive") return NO_RULES;
  const watched = pointers(draft.watch);
  return {
    filter: draft.conditions.map(({ field, op, value }) => ({ field: field.trim(), op, value: ruleValue(value) })),
    on_change: watched.length === 0 ? null : { fields: watched, per: draft.per.trim() || null },
    id_field: draft.id_field.trim() || null,
    include: pointers(draft.include),
  };
}

const startsOf = (draft: ListenerDraft): ListenerStarts => draft.routine === null ? { task: { task: draft.task.trim() } } : { routine: { id: draft.routine } };

export function checkCreate(draft: ListenerDraft): Checked<CreateListenerRequest> {
  const error = draftProblem(draft);
  if (error !== null) return { kind: "invalid", error };
  return { kind: "send", request: { name: draft.name.trim(), source: sourceOf(draft), rules: rulesOf(draft), starts: startsOf(draft), wakesPerHour: Number(draft.wakes) } };
}

export function enabledRequest(listener: Listener, enabled: boolean): UpdateListenerRequest {
  return { id: listener.id, name: null, source: null, rules: null, starts: null, enabled, wakesPerHour: null };
}

export function checkEdit(listener: Listener, draft: ListenerDraft): Checked<UpdateListenerRequest> {
  const error = draftProblem(draft);
  if (error !== null) return { kind: "invalid", error };

  const before = draftOf(listener);
  const changed = <T>(read: (draft: ListenerDraft) => T): T | null => {
    const next = read(draft);
    return JSON.stringify(next) === JSON.stringify(read(before)) ? null : next;
  };
  const request: UpdateListenerRequest = {
    id: listener.id, name: changed(form => form.name.trim()), source: changed(sourceOf), rules: changed(rulesOf), starts: changed(startsOf), enabled: null,
    wakesPerHour: changed(form => Number(form.wakes)),
  };
  const same = request.name === null && request.source === null && request.rules === null && request.starts === null && request.wakesPerHour === null;
  return same ? { kind: "unchanged" } : { kind: "send", request };
}

export function withSavedListener(list: Listener[], saved: Listener): Listener[] {
  return list.some(item => item.id === saved.id) ? list.map(item => item.id === saved.id ? saved : item) : [...list, saved];
}

/// The kind of a source and where it connects, without the path, which may hold something private.
export function sourceName(source: ListenerSource): string {
  if ("tractive" in source) return "Tractive";
  if ("mqtt" in source) return `MQTT at ${source.mqtt.host}`;
  const [kind, url] = "http" in source ? ["HTTP stream", source.http.url] : ["WebSocket", source.websocket.url];
  return `${kind} at ${URL.canParse(url) ? new URL(url).host : url}`;
}

/// How a listener is doing, in words.
export function stateText(listener: Listener): string {
  const because = (text: string) => listener.why === null ? text : `${text}: ${listener.why}`;
  switch (listener.state) {
    case "off": return "Off";
    case "routine_off": return because("Paused");
    case "connecting": return "Connecting…";
    case "connected": return "Connected";
    case "retrying": return because("Reconnecting");
    case "needs_user": return because("Stopped");
    case "unknown": return "On";
  }
}

/// How often it started its routine this hour, and what waits for the next start.
export function wakesText(listener: Listener): string {
  const waits = listener.waiting === 0 ? "" : `, ${listener.waiting} ${listener.waiting === 1 ? "event waits" : "events wait"}`;
  return `${listener.wakes_used} of ${listener.wakes_per_hour} wakes this hour${waits}`;
}

/// What the server shows of a source, live. One of these keys.
export type PreviewEvent = { connected: object } | { message: { text: string } } | { ended: { why: string } };

/// A look at a source: how it goes and the fields its messages had.
export interface Preview {
  state: "connecting" | "listening" | "ended";
  why: string;
  messages: number;
  /// The latest message, as sent.
  latest: string;
  fields: readonly HeardField[];
}

/// A field heard in a source's messages.
export interface HeardField {
  path: string;
  /// Its latest value.
  value: RuleValue;
  /// Its values so far, up to `MAX_VALUES`.
  values: readonly RuleValue[];
}

export const NEW_PREVIEW: Preview = { state: "connecting", why: "", messages: 0, latest: "", fields: [] };

export const MAX_VALUES = 20;
const MAX_FIELDS_SHOWN = 60;
const MAX_DEPTH = 6;

/// The values in a message by their JSON pointers. A path with a comma is left out, as the forms
/// keep commas between paths.
function leaves(value: unknown, path: string, depth: number): [string, RuleValue][] {
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") return path === "" || path.includes(",") ? [] : [[path, value]];
  if (typeof value !== "object" || value === null || depth === MAX_DEPTH) return [];
  return Object.entries(value).flatMap(([key, inner]) => leaves(inner, `${path}/${key.replaceAll("~", "~0").replaceAll("/", "~1")}`, depth + 1));
}

function parsed(text: string): unknown {
  try { return JSON.parse(text); } catch { return null; }
}

export function heard(preview: Preview, event: PreviewEvent): Preview {
  if ("connected" in event) return { ...preview, state: "listening" };
  if ("ended" in event) return { ...preview, state: "ended", why: event.ended.why };

  const fields = new Map(preview.fields.map(field => [field.path, field]));
  for (const [path, value] of leaves(parsed(event.message.text), "", 0)) {
    const values = fields.get(path)?.values ?? [];
    if (fields.size >= MAX_FIELDS_SHOWN && !fields.has(path)) continue;
    fields.set(path, { path, value, values: values.includes(value) || values.length === MAX_VALUES ? values : [...values, value] });
  }
  return { ...preview, state: "listening", messages: preview.messages + 1, latest: event.message.text, fields: [...fields.values()] };
}

/// What a heard field can do in a listener's rules.
export type FieldUse = "condition" | "watch" | "id_field" | "include";

export function usesField(draft: ListenerDraft, use: FieldUse, path: string): boolean {
  switch (use) {
    case "condition": return draft.conditions.some(condition => condition.field.trim() === path);
    case "id_field": return draft.id_field.trim() === path;
    case "watch": case "include": return pointers(draft[use]).includes(path);
  }
}

/// `draft` with the field used so, or no longer when it was.
export function withFieldUse(draft: ListenerDraft, use: FieldUse, { path, value }: HeardField): ListenerDraft {
  const used = usesField(draft, use, path);
  switch (use) {
    case "condition": {
      if (used) return { ...draft, conditions: draft.conditions.filter(condition => condition.field.trim() !== path) };
      const added = withCondition(draft), key = added.conditions.at(-1)?.key;
      return { ...added, conditions: added.conditions.map(condition => condition.key === key ? { ...condition, field: path, value: typedValue(value) } : condition) };
    }
    case "id_field": return { ...draft, id_field: used ? "" : path };
    case "watch": case "include": {
      const others = pointers(draft[use]).filter(other => other !== path);
      return { ...draft, [use]: (used ? others : [...others, path]).join(", ") };
    }
  }
}

/// The source as typed, to look at, or the first mistake in it.
export function checkPreview(draft: ListenerDraft): Checked<ListenerSource> {
  const error = sourceProblem(draft);
  return error === null ? { kind: "send", request: sourceOf(draft) } : { kind: "invalid", error };
}

export function refusal(error: unknown): ListenerError {
  return { field: "form", message: error instanceof Error ? error.message : String(error) };
}
