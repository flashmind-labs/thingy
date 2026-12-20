import { useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { Spinner } from "../ui/kit.tsx";
import {
  HOSTS_HINT, NAME_HINT, checkAdd, checkEdit, hostsText, refusal, withSaved, without, withoutAlways,
  type AddDraft, type EditDraft, type Secret, type SecretError, type SecretField,
} from "./secrets-state.ts";

/// Changes the listed secrets once the server has saved a change.
type ListEdit = (edit: (list: Secret[]) => Secret[]) => void;

const EMPTY_ADD: AddDraft = { name: "", value: "", hosts: "" };

/// Settings > Secrets: the user's secrets by name, each with the hosts it may
/// go to, and a form to add one. Values are write-only: typed once, sent to
/// the server, and never shown or kept here.
export function SecretsView({ secrets, update }: { secrets: Secret[]; update: ListEdit }) {
  return <>
    <div className="dmuted dmodels-intro">Commands the assistant runs can use these by name. The assistant never sees the values; Thingy sends them only to the hosts you allow.</div>
    <h3 className="dsec-title">Your secrets</h3>
    {secrets.length
      ? <div className="dsecrets">{secrets.map(secret => <SecretCard key={secret.name} secret={secret} update={update} />)}</div>
      : <div className="dmuted">No secrets yet.</div>}
    <h3 className="dsec-title">Add a secret</h3>
    <AddForm secrets={secrets} update={update} />
  </>;
}

/// The add form. Its value clears once saved, and on a refusal stays only
/// in its field.
function AddForm({ secrets, update }: { secrets: Secret[]; update: ListEdit }) {
  const [draft, setDraft] = useState<AddDraft>(EMPTY_ADD);
  const [error, setError] = useState<SecretError | null>(null);
  const [busy, setBusy] = useState(false);

  const add = async () => {
    const checked = checkAdd(draft, secrets);
    if (checked.kind !== "send") { setError(checked.kind === "invalid" ? checked.error : null); return; }

    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<Secret>("add_secret", { ...checked.request });
      update(list => withSaved(list, saved));
      setDraft(EMPTY_ADD);
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dform dsecret-add" aria-label="Add a secret" onSubmit={e => { e.preventDefault(); void add(); }}>
    <Field label="Name" hint={NAME_HINT} field="name" error={error}>
      <input id="secret-name" className="dmono" maxLength={200} placeholder="GITHUB_TOKEN" autoComplete="off" spellCheck={false} autoCapitalize="characters" disabled={busy}
        value={draft.name} onChange={e => { const name = e.currentTarget.value; setDraft(d => ({ ...d, name })); }} />
    </Field>
    <Field label="Value" hint="Write-only: Thingy never shows it again." field="value" error={error}>
      <input id="secret-value" type="password" maxLength={16384} placeholder="Paste the value" autoComplete="off" spellCheck={false} disabled={busy}
        value={draft.value} onChange={e => { const value = e.currentTarget.value; setDraft(d => ({ ...d, value })); }} />
    </Field>
    <Field label="Allowed hosts" hint={HOSTS_HINT} field="hosts" error={error}>
      <textarea id="secret-hosts" className="dmono" rows={2} maxLength={4000} placeholder="api.github.com, *.github.com" autoComplete="off" spellCheck={false} disabled={busy}
        value={draft.hosts} onChange={e => { const hosts = e.currentTarget.value; setDraft(d => ({ ...d, hosts })); }} />
    </Field>
    {error?.field === "form" && <div className="derr" role="alert">{error.message}</div>}
    <div className="dline">{busy ? <span className="dmuted"><Spinner /> Saving…</span> : <button type="submit" className="dbtn pri">Add secret</button>}</div>
  </form>;
}

/// What a secret's card shows below its name: nothing more, its edit form,
/// or the question before it is deleted.
type CardMode = { kind: "view" } | { kind: "edit"; draft: EditDraft } | { kind: "delete" };

/// One secret: its name, hosts and when it last changed, with Edit and Delete.
function SecretCard({ secret, update }: { secret: Secret; update: ListEdit }) {
  const [mode, setMode] = useState<CardMode>({ kind: "view" });
  const [error, setError] = useState<SecretError | null>(null);
  const [busy, setBusy] = useState(false);
  const close = () => { setMode({ kind: "view" }); setError(null); };

  const save = async (draft: EditDraft) => {
    const checked = checkEdit(secret, draft);
    if (checked.kind === "invalid") { setError(checked.error); return; }
    if (checked.kind === "unchanged") { close(); return; }

    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<Secret>("update_secret", { ...checked.request });
      update(list => withSaved(list, saved));
      close();
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke("delete_secret", { name: secret.name });
      update(list => without(list, secret.name));
    } catch (e) { setError(refusal(e)); setBusy(false); }
  };

  return <div className="dcard dsecret" role="group" aria-label={secret.name}>
    <div className="head"><span className="tt"><b className="dmono">{secret.name}</b><small>Updated {updatedOn(secret.updated_at)}</small></span></div>
    <div className="kv"><span>Hosts</span><span className="dmono">{hostsText(secret.hosts)}</span></div>
    {secret.always.length > 0 && <AlwaysList secret={secret} update={update} />}
    {secret.unreadable && <div className="derr dsecret-note" role="status">Thingy can no longer read this value. Enter it again.</div>}
    {mode.kind === "edit" && <EditForm secret={secret} draft={mode.draft} busy={busy} error={error}
      change={draft => setMode({ kind: "edit", draft })} save={() => void save(mode.draft)} cancel={close} />}
    {mode.kind !== "edit" && error?.field === "form" && <div className="derr dsecret-note" role="alert">{error.message}</div>}
    {mode.kind === "view" && <div className="acts">
      <button type="button" className="dbtn small" onClick={() => setMode({ kind: "edit", draft: { hosts: hostsText(secret.hosts), value: "" } })}>{secret.unreadable ? "Enter again" : "Edit"}</button>
      <button type="button" className="dbtn warn small" onClick={() => { setError(null); setMode({ kind: "delete" }); }}>Delete</button>
    </div>}
    {mode.kind === "delete" && <div className="acts">
      <span className="dmuted">Commands lose {secret.name} for good.</span>
      {busy ? <span className="dmuted"><Spinner /> Deleting…</span> : <>
        <button type="button" className="dbtn quiet small" onClick={close}>Cancel</button>
        <button type="button" className="dbtn warn small" onClick={() => void remove()}>Delete</button>
      </>}
    </div>}
  </div>;
}

/// The hosts a secret is always allowed on, each with Remove: once removed,
/// its next use there asks again.
function AlwaysList({ secret, update }: { secret: Secret; update: ListEdit }) {
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<SecretError | null>(null);

  const forget = async (host: string) => {
    setBusy(host);
    setError(null);
    try {
      await invoke("forget_secret_allow", { name: secret.name, host });
      update(list => withoutAlways(list, secret.name, host));
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(null); }
  };

  return <div className="dsecret-always" role="list" aria-label={`${secret.name} always allowed`}>
    <span className="dmuted">Always allowed, in every chat and routine</span>
    {secret.always.map(host => <div key={host} className="dline" role="listitem">
      <span className="dmono">{host}</span>
      {busy === host ? <span className="dmuted"><Spinner /> Removing…</span>
        : <button type="button" className="dbtn quiet small" aria-label={`Stop always allowing ${secret.name} for ${host}`} disabled={busy !== null} onClick={() => void forget(host)}>Remove</button>}
    </div>)}
    {error && <div className="derr" role="alert">{error.message}</div>}
  </div>;
}

/// A secret's hosts and a new value; an empty value keeps the one saved.
function EditForm(p: { secret: Secret; draft: EditDraft; busy: boolean; error: SecretError | null; change(draft: EditDraft): void; save(): void; cancel(): void }) {
  const { draft } = p;
  const id = `secret-${p.secret.name}`;

  return <form className="dform dmcp" aria-label={`Edit ${p.secret.name}`} onSubmit={e => { e.preventDefault(); p.save(); }}>
    <Field label="Allowed hosts" hint={HOSTS_HINT} field="hosts" error={p.error}>
      <textarea id={`${id}-hosts`} className="dmono" rows={2} maxLength={4000} autoComplete="off" spellCheck={false} disabled={p.busy}
        value={draft.hosts} onChange={e => p.change({ ...draft, hosts: e.currentTarget.value })} />
    </Field>
    <Field label="New value" hint={p.secret.unreadable ? "Enter the value again." : "Leave empty to keep the saved value."} field="value" error={p.error}>
      <input id={`${id}-value`} type="password" maxLength={16384} placeholder={p.secret.unreadable ? "Paste the value" : "Unchanged"} autoComplete="off" spellCheck={false} disabled={p.busy}
        value={draft.value} onChange={e => p.change({ ...draft, value: e.currentTarget.value })} />
    </Field>
    {p.error?.field === "form" && <div className="derr" role="alert">{p.error.message}</div>}
    <div className="dline">{p.busy ? <span className="dmuted"><Spinner /> Saving…</span> : <>
      <button type="submit" className="dbtn pri small">Save</button>
      <button type="button" className="dbtn quiet small" onClick={p.cancel}>Cancel</button>
    </>}</div>
  </form>;
}

/// A labelled input with its hint, or the mistake on it in the hint's place.
function Field({ label, hint, field, error, children }: { label: string; hint: string; field: SecretField; error: SecretError | null; children: ReactNode }) {
  const wrong = error?.field === field ? error.message : null;
  return <label className={`dfield${wrong === null ? "" : " err"}`}><span>{label}</span>{children}<small className="note" role={wrong === null ? undefined : "alert"}>{wrong ?? hint}</small></label>;
}

/// "3 Dec 2026".
function updatedOn(ms: number) {
  return new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}
