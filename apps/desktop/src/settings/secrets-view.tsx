import { useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Icon } from "../ui/icons.tsx";
import { FormEnd, FormRow, IconAction, Spinner } from "../ui/kit.tsx";
import {
  HOSTS_HINT, checkAdd, checkEdit, hostsText, refusal, withSaved, without, withoutAlways,
  type AddDraft, type EditDraft, type Secret, type SecretError,
} from "./secrets-state.ts";

/// Changes the listed secrets once the server has saved a change.
type ListEdit = (edit: (list: Secret[]) => Secret[]) => void;

const EMPTY_ADD: AddDraft = { name: "", value: "", hosts: "" };

/// Settings > Secrets: the user's secrets by name, each with the hosts it may
/// go to, and a form to add one, open from the start when there are none. Values are write-only: typed once, sent to
/// the server, and never shown or kept here.
export function SecretsView({ secrets, update, startAdding }: { secrets: Secret[]; update: ListEdit; startAdding: boolean }) {
  const [adding, setAdding] = useState(startAdding);
  const none = secrets.length === 0;

  return <>
    <div className="dsecret-intro">
      <p>Commands can use secrets by name. The assistant never sees the values.</p>
      <svg viewBox="0 0 168 90" aria-hidden="true">
        <g stroke="currentColor" strokeLinejoin="round" strokeWidth="1.5">
          <g transform="rotate(10 96 40)">
            <rect x="57" y="12" width="82" height="48" rx="9" fill="var(--surface)" />
            <rect x="57" y="12" width="82" height="48" rx="9" fill="currentColor" opacity=".17" />
            <path d="M58 25h80" />
          </g>
          <g transform="rotate(-9 76 52)">
            <rect x="31" y="32" width="93" height="46" rx="9" fill="var(--ink)" />
            <rect x="31" y="29" width="93" height="46" rx="9" fill="currentColor" />
            <path d="M46 49v-3a5 5 0 0 1 10 0v3" stroke="var(--on-accent)" fill="none" strokeWidth="2" />
            <rect x="43" y="49" width="16" height="12" rx="3" fill="var(--on-accent)" stroke="none" />
            {[72, 84, 96, 108].map(x => <circle key={x} cx={x} cy="52" r="2.6" fill="var(--on-accent)" stroke="none" />)}
          </g>
          <path d="M29 12v12m-6-6h12m109 44v8m-4-4h8" strokeLinecap="round" />
        </g>
      </svg>
    </div>
    {!none && <div className="dsec-title dsplit"><h3>Your secrets</h3>{!adding && <IconAction icon="plus" label="Add a secret" disabled={false} run={() => setAdding(true)} />}</div>}
    {(none || adding) && <AddForm secrets={secrets} update={update} close={none ? null : () => setAdding(false)} added={() => setAdding(false)} />}
    {!none && <div className="dfrows new">{secrets.map(secret => <SecretRow key={secret.name} secret={secret} update={update} />)}</div>}
  </>;
}

/// The add form, gone with its value once saved. On a refusal the value stays
/// only in its field. `close` is null when there is no list to go back to.
function AddForm({ secrets, update, close, added }: { secrets: Secret[]; update: ListEdit; close: (() => void) | null; added(): void }) {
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
      added();
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dfrows new" aria-label="Add a secret" onSubmit={e => { e.preventDefault(); void add(); }}>
    <FormRow title="Name" id="secret-name" error={mistake(error, "name")} note={null}>
      <input id="secret-name" className="url" maxLength={200} placeholder="GITHUB_TOKEN" autoComplete="off" spellCheck={false} autoCapitalize="characters" autoFocus={close !== null} disabled={busy}
        value={draft.name} onChange={e => { const name = e.currentTarget.value; setDraft(d => ({ ...d, name })); }} />
    </FormRow>
    <FormRow title="Value" id="secret-value" error={mistake(error, "value")} note={null}>
      <input id="secret-value" type="password" maxLength={16384} placeholder="Paste it here, it is not shown again" autoComplete="off" spellCheck={false} disabled={busy}
        value={draft.value} onChange={e => { const value = e.currentTarget.value; setDraft(d => ({ ...d, value })); }} />
    </FormRow>
    <HostsRow id="secret-hosts" hosts={draft.hosts} error={error} busy={busy} change={hosts => setDraft(d => ({ ...d, hosts }))} />
    <FormEnd submit="Add secret" busy={busy ? "Saving…" : null} ready={true} error={mistake(error, "form")} cancel={close} />
  </form>;
}

/// What a secret's row shows below its name: nothing more, its edit form,
/// or the question before it is deleted.
type RowMode = { kind: "view" } | { kind: "edit"; draft: EditDraft } | { kind: "delete" };

/// One secret: its name, hosts and when it last changed, with Edit and Delete.
function SecretRow({ secret, update }: { secret: Secret; update: ListEdit }) {
  const [mode, setMode] = useState<RowMode>({ kind: "view" });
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

  return <div className="dsecret-row" role="group" aria-label={secret.name}>
    <div className="dsecret-top">
      <Icon name="key" size={16} />
      <span className="tt"><b className="dmono">{secret.name}</b><small><span className="dmono">{hostsText(secret.hosts)}</span> · {secret.source ? secret.source : `Updated ${updatedOn(secret.updated_at)}`}</small></span>
      {secret.source
        ? <span className="dtag">{secret.source}</span>
        : mode.kind === "view" && <>
            <IconAction icon="edit" label={secret.unreadable ? "Enter again" : "Edit"} disabled={false} run={() => setMode({ kind: "edit", draft: { hosts: hostsText(secret.hosts), value: "" } })} />
            <IconAction icon="remove" label="Delete" disabled={false} run={() => { setError(null); setMode({ kind: "delete" }); }} />
          </>}
    </div>
    {secret.unreadable && <div className="derr dsecret-under" role="status">Thingy can no longer read this value. Enter it again.</div>}
    {secret.always.length > 0 && <AlwaysList secret={secret} update={update} />}
    {mode.kind === "edit" && <EditForm secret={secret} draft={mode.draft} busy={busy} error={error}
      change={draft => setMode({ kind: "edit", draft })} save={() => void save(mode.draft)} cancel={close} />}
    {mode.kind === "delete" && <div className="dfrows-end">
      <span className={error ? "derr" : "dmuted"} role={error ? "alert" : undefined}>{error?.message ?? `Delete ${secret.name}? Commands will lose access permanently.`}</span>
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

  return <div className="dsecret-under" role="list" aria-label={`${secret.name} always allowed`}>
    <small className="dmuted">Always allowed, in every chat and routine</small>
    {secret.always.map(host => <div key={host} className="dsecret-host" role="listitem">
      <span className="dmono">{host}</span>
      {busy === host ? <span className="dmuted"><Spinner /> Removing…</span>
        : <IconAction icon="x" label={`Stop always allowing ${secret.name} for ${host}`} disabled={busy !== null} run={() => void forget(host)} />}
    </div>)}
    {error && <div className="derr" role="alert">{error.message}</div>}
  </div>;
}

/// A secret's hosts and a new value; an empty value keeps the one saved.
function EditForm(p: { secret: Secret; draft: EditDraft; busy: boolean; error: SecretError | null; change(draft: EditDraft): void; save(): void; cancel(): void }) {
  const { draft } = p;
  const id = `secret-${p.secret.name}`;

  return <form className="dsecret-edit" aria-label={`Edit ${p.secret.name}`} onSubmit={e => { e.preventDefault(); p.save(); }}>
    <HostsRow id={`${id}-hosts`} hosts={draft.hosts} error={p.error} busy={p.busy} change={hosts => p.change({ ...draft, hosts })} />
    <FormRow title="New value" id={`${id}-value`} error={mistake(p.error, "value")} note={null}>
      <input id={`${id}-value`} type="password" maxLength={16384} placeholder={p.secret.unreadable ? "Paste the value again" : "Leave empty to keep the saved value"} autoComplete="off" spellCheck={false} disabled={p.busy}
        value={draft.value} onChange={e => p.change({ ...draft, value: e.currentTarget.value })} />
    </FormRow>
    <FormEnd submit="Save" busy={p.busy ? "Saving…" : null} ready={true} error={mistake(p.error, "form")} cancel={p.cancel} />
  </form>;
}

/// The hosts a secret may go to. Its box takes several lines, since a pasted
/// list may have one host on each.
function HostsRow({ id, hosts, error, busy, change }: { id: string; hosts: string; error: SecretError | null; busy: boolean; change(hosts: string): void }) {
  const wrong = mistake(error, "hosts");

  return <FormRow title="Allowed hosts" id={id} error={wrong} note={wrong ? null : HOSTS_HINT}>
    <textarea id={id} className="url" rows={1} maxLength={4000} placeholder="api.github.com, *.github.com" autoComplete="off" spellCheck={false} disabled={busy}
      value={hosts} onChange={e => change(e.currentTarget.value)} />
  </FormRow>;
}

/// The mistake on `field`, or nothing.
function mistake(error: SecretError | null, field: SecretError["field"]): string {
  return error?.field === field ? error.message : "";
}

/// "3 Dec 2026".
function updatedOn(ms: number) {
  return new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}
