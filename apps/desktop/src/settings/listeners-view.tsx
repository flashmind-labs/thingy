import { useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { Icon } from "../ui/icons.tsx";
import { FormEnd, FormRow, IconAction, Segments, Spinner } from "../ui/kit.tsx";
import type { Cron } from "../lists/routines.ts";
import type { Secret } from "./secrets-state.ts";
import { ListenerPreview } from "./listeners-preview.tsx";
import {
  EMPTY, OPS, SIGNALS, checkCreate, checkEdit, draftOf, enabledRequest, refusal, sourceName, stateText, wakesText, withCondition, withSavedListener,
  type AuthKind, type ConditionDraft, type Listener, type ListenerDraft, type ListenerError, type ListenerField, type ListenerRoutine, type Op, type SourceKind,
  type StreamFormat, type UpdateListenerRequest,
} from "./listeners-state.ts";

type ListEdit = (edit: (list: Listener[]) => Listener[]) => void;

/// What the forms offer to pick from.
interface Choices {
  secrets: readonly Secret[];
  routines: readonly ListenerRoutine[];
  openSecrets(): void;
}

/// How often the page reads how the listeners are doing.
const REFRESH_MS = 3000;
const ROUTINE_SCHEDULE = "event:listeners";

const KINDS: readonly (readonly [SourceKind, string])[] = [["http", "HTTP"], ["websocket", "WebSocket"], ["mqtt", "MQTT"], ["tractive", "Tractive"]];
const FORMATS: readonly (readonly [StreamFormat, string])[] = [["json_lines", "JSON lines"], ["server_sent_events", "Server-sent events"]];
const AUTHS: readonly (readonly [AuthKind, string])[] = [["none", "None"], ["bearer", "Bearer"], ["basic", "Basic"], ["header", "Header"], ["query", "Query"]];
const AUTH_NAMES: Record<Exclude<AuthKind, "none" | "bearer">, string> = { basic: "User name", header: "Header name", query: "Parameter" };

/// Settings > Listeners: each with how it is doing, and a form to add one, open from the
/// start when there are none.
export function ListenersView({ listeners, secrets, update, openSecrets, startAdding }: { listeners: Listener[]; secrets: Secret[]; update: ListEdit; openSecrets(): void; startAdding: boolean }) {
  const [adding, setAdding] = useState(startAdding);
  const [routines, setRoutines] = useState<ListenerRoutine[]>([]);
  // An answer to a read that began before a change would show what was there before.
  const version = useRef(0);
  const change: ListEdit = edit => { version.current++; update(edit); };

  useEffect(() => {
    let open = true, timer: ReturnType<typeof setTimeout>;

    const read = async () => {
      const started = version.current;
      // One missed read keeps what is shown.
      const [next, crons] = await Promise.all([
        invoke<Listener[] | null>("list_listeners").catch(() => null),
        invoke<Cron[] | null>("list_crons").catch(() => null),
      ]);
      if (!open) return;
      if (next !== null && version.current === started) update(() => next);
      if (crons !== null) setRoutines(crons.filter(cron => cron.schedule === ROUTINE_SCHEDULE).map(({ id, label, enabled }) => ({ id, label, enabled })));
      timer = setTimeout(() => void read(), REFRESH_MS);
    };
    void read();

    return () => { open = false; clearTimeout(timer); };
    // The page reads for as long as it is open, whatever it draws meanwhile.
  }, []);

  const none = listeners.length === 0;
  const choices: Choices = { secrets, routines, openSecrets };

  return <>
    <div className="dmuted dmodels-intro">Thingy keeps a connection open to each stream and starts a routine when something you chose happens. It uses no model while it waits.</div>
    <div className="dsec-title dsplit"><h3>{none ? "Add a listener" : "Your listeners"}</h3>{!none && !adding && <IconAction icon="plus" label="Add a listener" disabled={false} run={() => setAdding(true)} />}</div>
    {(none || adding) && <AddForm choices={choices} update={change} close={none ? null : () => setAdding(false)} added={() => setAdding(false)} />}
    {!none && <div className="dfrows new">{listeners.map(listener => <ListenerRow key={listener.id} listener={listener} choices={choices} update={change} />)}</div>}
  </>;
}

function AddForm({ choices, update, close, added }: { choices: Choices; update: ListEdit; close: (() => void) | null; added(): void }) {
  const [draft, setDraft] = useState<ListenerDraft>(EMPTY);
  const [error, setError] = useState<ListenerError | null>(null);
  const [busy, setBusy] = useState(false);

  const add = async () => {
    const checked = checkCreate(draft);
    if (checked.kind !== "send") { setError(checked.kind === "invalid" ? checked.error : null); return; }

    setBusy(true);
    setError(null);
    try {
      const made = await invoke<Listener>("create_listener", { ...checked.request });
      update(list => withSavedListener(list, made));
      setDraft(EMPTY);
      added();
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dfrows new" aria-label="Add a listener" onSubmit={e => { e.preventDefault(); void add(); }}>
    <ListenerFields id="listener" draft={draft} choices={choices} busy={busy} error={error} focus={close !== null} change={setDraft} refuse={setError} />
    <FormRow title="Starts" id={null} error="" note={null}><span className="dfrow-text">Off, until you turn it on in the list.</span></FormRow>
    <FormEnd submit="Add listener" busy={busy ? "Adding…" : null} ready={true} error={mistake(error, "form")} cancel={close} />
  </form>;
}

/// What a listener's row shows below its name: nothing more, its edit form, or the question
/// before it is deleted.
type RowMode = { kind: "view" } | { kind: "edit"; draft: ListenerDraft } | { kind: "delete" };

/// One listener: where it connects and how it is doing, with Edit, Delete and whether it is on.
function ListenerRow({ listener, choices, update }: { listener: Listener; choices: Choices; update: ListEdit }) {
  const [mode, setMode] = useState<RowMode>({ kind: "view" });
  const [error, setError] = useState<ListenerError | null>(null);
  const [busy, setBusy] = useState(false);
  const close = () => { setMode({ kind: "view" }); setError(null); };

  const send = async (request: UpdateListenerRequest) => {
    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<Listener>("update_listener", { ...request });
      update(list => withSavedListener(list, saved));
      close();
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  const save = (draft: ListenerDraft) => {
    const checked = checkEdit(listener, draft);
    if (checked.kind === "invalid") { setError(checked.error); return; }
    if (checked.kind === "unchanged") { close(); return; }
    void send(checked.request);
  };

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke("delete_listener", { id: listener.id });
      update(list => list.filter(item => item.id !== listener.id));
    } catch (e) { setError(refusal(e)); setBusy(false); }
  };

  const routine = choices.routines.find(one => one.id === listener.routine_id);
  const facts = [
    listener.last_event_at === null ? "No events yet" : `Last event ${formatTime(listener.last_event_at)}`,
    ...routine === undefined ? [] : [`Starts ${routine.label}`],
    ...listener.enabled ? [wakesText(listener)] : [],
  ].join(" · ");

  return <div className="dsecret-row" role="group" aria-label={listener.name}>
    <div className="dsecret-top">
      <Icon name="listener" size={16} />
      <span className="tt">
        <b>{listener.name}</b>
        <small>{sourceName(listener.source)}</small>
        <small className={listener.state === "needs_user" ? "derr" : undefined}>{stateText(listener)}</small>
        <small>{facts}</small>
      </span>
      {mode.kind === "view" && <>
        <IconAction icon="edit" label="Edit" disabled={busy} run={() => { setError(null); setMode({ kind: "edit", draft: draftOf(listener) }); }} />
        <IconAction icon="remove" label="Delete" disabled={busy} run={() => { setError(null); setMode({ kind: "delete" }); }} />
        <button type="button" className="dswitch" role="switch" aria-label={`Use ${listener.name}`} aria-checked={listener.enabled} disabled={busy} onClick={() => void send(enabledRequest(listener, !listener.enabled))} />
      </>}
    </div>
    {mode.kind === "view" && error && <div className="derr dsecret-under" role="alert">{error.message}</div>}
    {mode.kind === "edit" && <form className="dsecret-edit" aria-label={`Edit ${listener.name}`} onSubmit={e => { e.preventDefault(); save(mode.draft); }}>
      <ListenerFields id={`listener-${listener.id}`} draft={mode.draft} choices={choices} busy={busy} error={error} focus={true} change={draft => setMode({ kind: "edit", draft })} refuse={setError} />
      <FormEnd submit="Save" busy={busy ? "Saving…" : null} ready={true} error={mistake(error, "form")} cancel={close} />
    </form>}
    {mode.kind === "delete" && <div className="dfrows-end">
      <span className={error ? "derr" : "dmuted"} role={error ? "alert" : undefined}>{error?.message ?? `Delete ${listener.name}? Its routine stays.`}</span>
      {busy ? <span className="dmuted"><Spinner /> Deleting…</span> : <>
        <button type="button" className="dbtn quiet small" onClick={close}>Cancel</button>
        <button type="button" className="dbtn warn small" onClick={() => void remove()}>Delete</button>
      </>}
    </div>}
  </div>;
}

/// What every part of the form needs.
interface FieldsProps {
  id: string;
  draft: ListenerDraft;
  choices: Choices;
  busy: boolean;
  error: ListenerError | null;
  change(draft: ListenerDraft): void;
  /// Shows a mistake on its field.
  refuse(error: ListenerError | null): void;
}

type TextField = "name" | "url" | "auth_name" | "host" | "port" | "topic" | "username" | "watch" | "per" | "id_field" | "include" | "wakes";
type SecretField = "email_secret" | "password_secret" | "auth_secret" | "login_secret";

/// The fields of the add and edit forms.
function ListenerFields(p: FieldsProps & { focus: boolean }) {
  const { id, draft, choices, busy, error, change } = p;
  // A routine that is off cannot be picked, but the one it has stays on offer.
  const offered = choices.routines.filter(routine => routine.enabled || routine.id === draft.routine);
  const gone = draft.routine !== null && !offered.some(routine => routine.id === draft.routine);

  return <>
    <TextRow {...p} field="name" title="Name" placeholder="Dog tracker" note={null} mono={false} />
    <FormRow title="Listen to" id={null} error="" note={draft.kind === "tractive" ? "Tractive publishes no API for this, so it may stop working when they change it." : null}>
      <Segments title="Listen to" options={KINDS} value={draft.kind} disabled={() => busy} pick={kind => change({ ...draft, kind })} />
    </FormRow>
    <SourceFields {...p} />
    {draft.kind !== "tractive" && <><ListenerPreview draft={draft} busy={busy} change={change} refuse={p.refuse} /><RuleFields {...p} /></>}
    <FormRow title="Then" id={`${id}-routine`} error="" note={null}>
      <span className="dfrow-pick"><select id={`${id}-routine`} disabled={busy} value={draft.routine ?? ""} onChange={e => change({ ...draft, routine: e.currentTarget.value || null })}>
        <option value="">Start a new routine</option>
        {gone && draft.routine !== null && <option value={draft.routine}>A deleted routine</option>}
        {offered.map(routine => <option key={routine.id} value={routine.id}>{`Start ${routine.label}${routine.enabled ? "" : " (off)"}`}</option>)}
      </select><Icon name="caretDown" size={14} /></span>
    </FormRow>
    {draft.routine === null && <FormRow title="What to do" id={`${id}-task`} error={mistake(error, "task")} note="Its runs only read. They cannot send, change or delete anything.">
      <textarea id={`${id}-task`} rows={1} maxLength={4000} placeholder="Tell me the battery is low" disabled={busy} value={draft.task} onChange={e => change({ ...draft, task: e.currentTarget.value })} />
    </FormRow>}
    <TextRow {...p} field="wakes" title="Wakes an hour" placeholder="6" note="At most. Past that, events wait and go into the next run together." mono={false} />
  </>;
}

/// Where the events come from and what signs in there.
function SourceFields(p: FieldsProps) {
  const { draft, busy, error, change } = p;

  switch (draft.kind) {
    case "tractive": return <>
      <SecretRow {...p} field="email_secret" title="Email" hosts="*.tractive.com" />
      <SecretRow {...p} field="password_secret" title="Password" hosts="*.tractive.com" />
      <FormRow title="Tell me about" id={null} error={mistake(error, "signals")} note="Its position is never saved or passed on.">
        <div className="dfrow-checks" role="group" aria-label="Tell me about">
          {SIGNALS.map(([signal, label]) => <label key={signal}><input type="checkbox" checked={draft.signals.includes(signal)} disabled={busy}
            onChange={e => change({ ...draft, signals: e.currentTarget.checked ? [...draft.signals, signal] : draft.signals.filter(other => other !== signal) })} /> {label}</label>)}
        </div>
      </FormRow>
    </>;
    case "http": return <>
      <TextRow {...p} field="url" title="Address" placeholder="https://stream.example.com/events" note={null} mono={true} />
      <FormRow title="Method" id={null} error="" note={null}><Segments title="Method" options={[["get", "GET"], ["post", "POST"]]} value={draft.method} disabled={() => busy} pick={method => change({ ...draft, method })} /></FormRow>
      <FormRow title="Format" id={null} error="" note={null}><Segments title="Format" options={FORMATS} value={draft.format} disabled={() => busy} pick={format => change({ ...draft, format })} /></FormRow>
      <AuthFields {...p} />
    </>;
    case "websocket": return <>
      <TextRow {...p} field="url" title="Address" placeholder="wss://stream.example.com/events" note={null} mono={true} />
      <AuthFields {...p} />
      <FormRow title="Send first" id={`${p.id}-send`} error={mistake(error, "send")} note="One message a line, sent once connected. Write a secret as {{NAME}}, with its name in Settings > Secrets.">
        <textarea id={`${p.id}-send`} className="url" rows={1} placeholder="Optional, such as a login or a subscription" spellCheck={false} disabled={busy} value={draft.send} onChange={e => change({ ...draft, send: e.currentTarget.value })} />
      </FormRow>
    </>;
    case "mqtt": return <>
      <TextRow {...p} field="host" title="Broker" placeholder="broker.example.com" note={null} mono={true} />
      <TextRow {...p} field="port" title="Port" placeholder="8883" note="Always over TLS." mono={true} />
      <TextRow {...p} field="topic" title="Topic" placeholder="home/+/state" note={null} mono={true} />
      <TextRow {...p} field="username" title="User name" placeholder="Optional" note={null} mono={false} />
      <SecretRow {...p} field="login_secret" title="Password" hosts={draft.host.trim()} />
    </>;
  }
}

function AuthFields(p: FieldsProps) {
  const { draft, busy, change } = p;
  const host = URL.canParse(draft.url) ? new URL(draft.url).hostname : "";

  return <>
    <FormRow title="Sign-in" id={null} error="" note={null}><Segments title="Sign-in" options={AUTHS} value={draft.auth} disabled={() => busy} pick={auth => change({ ...draft, auth })} /></FormRow>
    {draft.auth !== "none" && draft.auth !== "bearer" && <TextRow {...p} field="auth_name" title={AUTH_NAMES[draft.auth]} placeholder="" note={null} mono={false} />}
    {draft.auth !== "none" && <SecretRow {...p} field="auth_secret" title="Secret" hosts={host} />}
  </>;
}

/// Which messages start the routine.
function RuleFields(p: FieldsProps) {
  const { id, draft, busy, error, change } = p;
  const edit = (key: number, part: Partial<ConditionDraft>) => change({ ...draft, conditions: draft.conditions.map(one => one.key === key ? { ...one, ...part } : one) });

  return <>
    <FormRow title="Only when" id={null} error={mistake(error, "conditions")} note={draft.conditions.length > 1 ? "All must hold." : null}>
      <div className="dfrow-pairs" role="group" aria-label="Only when">
        {draft.conditions.map((condition, index) => <div className="dpair dcondition" key={condition.key}>
          <input aria-label={`Field ${index + 1}`} className="url" maxLength={200} placeholder="/device/state" autoComplete="off" spellCheck={false} disabled={busy} value={condition.field} onChange={e => edit(condition.key, { field: e.currentTarget.value })} />
          <span className="dfrow-pick"><select aria-label={`Comparison ${index + 1}`} disabled={busy} value={condition.op} onChange={e => edit(condition.key, { op: pickedOp(e.currentTarget.value) })}>
            {OPS.map(([op, label]) => <option key={op} value={op}>{label}</option>)}
          </select><Icon name="caretDown" size={14} /></span>
          <input id={`${id}-value-${condition.key}`} aria-label={`Value ${index + 1}`} className="url" maxLength={200} placeholder="open" autoComplete="off" spellCheck={false} disabled={busy} value={condition.value} onChange={e => edit(condition.key, { value: e.currentTarget.value })} />
          <IconAction icon="x" label={`Remove condition ${index + 1}`} disabled={busy} run={() => change({ ...draft, conditions: draft.conditions.filter(one => one.key !== condition.key) })} />
        </div>)}
        <IconAction icon="plus" label="Add condition" disabled={busy} run={() => change(withCondition(draft))} />
      </div>
    </FormRow>
    <TextRow {...p} field="watch" title="On change of" placeholder="Optional, such as /state, /level" note="The first value seen starts nothing. Empty: every new message counts." mono={true} />
    {draft.watch.trim() !== "" && <TextRow {...p} field="per" title="For each" placeholder="Optional, such as /device_id" note="The field that names the device, when several share the stream." mono={true} />}
    <TextRow {...p} field="id_field" title="Event id" placeholder="Optional, such as /id" note="Without it, identical messages count once in 14 days." mono={true} />
    <TextRow {...p} field="include" title="Share only" placeholder="Optional, such as /state, /name" note="The fields the routine reads and the server keeps. Empty: all of them." mono={true} />
  </>;
}

function TextRow({ id, draft, busy, error, change, field, title, placeholder, note, mono, focus = false }: FieldsProps & { field: TextField; title: string; placeholder: string; note: ReactNode; mono: boolean; focus?: boolean }) {
  return <FormRow title={title} id={`${id}-${field}`} error={mistake(error, field)} note={note}>
    <input id={`${id}-${field}`} className={mono ? "url" : undefined} maxLength={field === "name" ? 120 : 2000} placeholder={placeholder} autoComplete="off" spellCheck={false} autoFocus={focus} disabled={busy}
      value={draft[field]} onChange={e => change({ ...draft, [field]: e.currentTarget.value })} />
  </FormRow>;
}

/// Picks one of the user's secrets by name. `hosts` is where it has to be allowed.
function SecretRow({ id, draft, choices, busy, error, change, field, title, hosts }: FieldsProps & { field: SecretField; title: string; hosts: string }) {
  const picked = draft[field];
  const gone = picked !== "" && !choices.secrets.some(secret => secret.name === picked);

  return <FormRow title={title} id={`${id}-${field}`} error={mistake(error, field)} note={<>From Settings &gt; Secrets{hosts === "" ? "" : `, allowed for ${hosts}`}. <button type="button" className="dlink" onClick={choices.openSecrets}>Open Secrets</button></>}>
    <span className="dfrow-pick"><select id={`${id}-${field}`} disabled={busy} value={picked} onChange={e => change({ ...draft, [field]: e.currentTarget.value })}>
      <option value="">Pick a secret</option>
      {gone && <option value={picked}>{picked} (deleted)</option>}
      {choices.secrets.map(secret => <option key={secret.name} value={secret.name}>{secret.name}</option>)}
    </select><Icon name="caretDown" size={14} /></span>
  </FormRow>;
}

const pickedOp = (value: string): Op => OPS.find(([op]) => op === value)?.[0] ?? "equals";

/// The mistake on `field`, or nothing.
function mistake(error: ListenerError | null, field: ListenerField | "form"): string {
  return error?.field === field ? error.message : "";
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}
