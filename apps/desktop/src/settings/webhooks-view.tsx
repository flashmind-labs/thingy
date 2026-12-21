import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { Spinner } from "../ui/kit.tsx";
import { cachedBots, loadBotsCache } from "../lists/bots.ts";
import type { Bot } from "../lists/bots-state.ts";
import {
  checkCreate, checkEdit, checkPublicUrl, refusal, withPublicUrl, withSavedWebhook, withoutWebhook,
  type CreateWebhookDraft, type CreatedWebhook, type EditWebhookDraft, type Webhook,
  type WebhookError, type WebhookField, type WebhooksState,
} from "./webhooks-state.ts";

type StateEdit = (edit: (state: WebhooksState) => WebhooksState) => void;

const EMPTY_CREATE: CreateWebhookDraft = {
  name: "",
  custom_domain: "",
  secret: "",
  generate_secret: true,
  prompt: "",
  bot_id: null,
};

export function WebhooksView({ state, update }: { state: WebhooksState; update: StateEdit }) {
  const [revealedSecret, setRevealedSecret] = useState<{ name: string; secret: string } | null>(null);
  const [bots, setBots] = useState<Bot[]>(() => cachedBots());
  useEffect(() => { void loadBotsCache().then(setBots); }, []);

  return <>
    <div className="dmuted dmodels-intro">
      Inbound webhooks let external services POST events to Thingy. Deliveries enter the events pipeline for triage and follow-up.
    </div>
    <h3 className="dsec-title">Public URL</h3>
    <PublicUrlForm state={state} update={update} />
    {revealedSecret && <GeneratedSecretBanner
      name={revealedSecret.name}
      secret={revealedSecret.secret}
      dismiss={() => setRevealedSecret(null)}
    />}
    <h3 className="dsec-title">Your webhooks</h3>
    {state.webhooks.length
      ? <div className="dsecrets">{state.webhooks.map(webhook =>
        <WebhookCard key={webhook.id} webhook={webhook} bots={bots} update={update} />)}</div>
      : <div className="dmuted">No webhooks yet.</div>}
    <h3 className="dsec-title">Add a webhook</h3>
    <CreateWebhookForm
      bots={bots}
      update={update}
      onCreated={created => {
        if (created.generated_secret !== null) {
          setRevealedSecret({ name: created.webhook.name, secret: created.generated_secret });
        }
      }}
    />
  </>;
}

function PublicUrlForm({ state, update }: { state: WebhooksState; update: StateEdit }) {
  const [value, setValue] = useState(state.public_url ?? "");
  const [error, setError] = useState<WebhookError | null>(null);
  const [busy, setBusy] = useState(false);

  const save = async (nextRaw: string) => {
    const checked = checkPublicUrl(nextRaw, state.public_url);
    if (checked.kind === "invalid") { setError(checked.error); return; }
    if (checked.kind === "unchanged") { setError(null); return; }

    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<string | null>("set_public_url", { url: checked.request });
      update(prev => withPublicUrl(prev, saved));
      setValue(saved ?? "");
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dform" aria-label="Public URL" onSubmit={e => { e.preventDefault(); void save(value); }}>
    {state.http_listen && <div className="dfield">
      <span>Local HTTP origin</span>
      <div className="f"><span className="dmono" style={{ fontSize: 13, userSelect: "text" }}>{state.http_listen}</span></div>
    </div>}
    <Field label="Server public URL" hint="Full http:// or https:// URL pointing at this server, e.g. https://hooks.example.com" field="public_url" error={error}>
      <input id="webhook-public-url" className="dmono" maxLength={512} placeholder="https://hooks.example.com" autoComplete="off" spellCheck={false} disabled={busy}
        value={value} onChange={e => setValue(e.currentTarget.value)} />
    </Field>
    {error?.field === "form" && <div className="derr" role="alert">{error.message}</div>}
    <div className="dline">
      {busy ? <span className="dmuted"><Spinner /> Saving…</span> : <>
        <button type="submit" className="dbtn pri">Save URL</button>
        {state.public_url !== null && <button type="button" className="dbtn quiet" onClick={() => void save("")}>Clear</button>}
      </>}
    </div>
  </form>;
}

function GeneratedSecretBanner({ name, secret, dismiss }: { name: string; secret: string; dismiss: () => void }) {
  const [copied, setCopied] = useState(false);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(secret);
      setCopied(true);
    } catch {
      // Clipboard may be unavailable in tests.
    }
  };

  return <div className="dcard" role="status">
    <div className="head"><span className="tt"><b>Signing secret for {name}</b><small>Shown once. Copy it into your webhook sender now.</small></span></div>
    <div className="kv"><span>Secret</span><span className="dmono">{secret}</span></div>
    <div className="acts">
      <button type="button" className="dbtn small pri" onClick={() => void copy()}>{copied ? "Copied" : "Copy secret"}</button>
      <button type="button" className="dbtn small quiet" onClick={dismiss}>Dismiss</button>
    </div>
  </div>;
}

function CreateWebhookForm({ bots, update, onCreated }: { bots: Bot[]; update: StateEdit; onCreated: (created: CreatedWebhook) => void }) {
  const [draft, setDraft] = useState<CreateWebhookDraft>(EMPTY_CREATE);
  const [error, setError] = useState<WebhookError | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    const checked = checkCreate(draft);
    if (checked.kind !== "send") { setError(checked.kind === "invalid" ? checked.error : null); return; }

    setBusy(true);
    setError(null);
    try {
      const created = await invoke<CreatedWebhook>("create_webhook", { ...checked.request, botId: checked.request.bot_id ?? null });
      update(prev => withSavedWebhook(prev, created.webhook));
      setDraft(EMPTY_CREATE);
      onCreated(created);
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dform dsecret-add" aria-label="Add a webhook" onSubmit={e => { e.preventDefault(); void submit(); }}>
    <Field label="Name" hint="Short label, such as Stripe Billing or GitHub Deploy." field="name" error={error}>
      <input id="webhook-name" maxLength={120} placeholder="GitHub Deploy" autoComplete="off" disabled={busy}
        value={draft.name} onChange={e => { const name = e.currentTarget.value; setDraft(d => ({ ...d, name })); }} />
    </Field>
    <Field label="Custom domain (optional)" hint="Overrides the server public URL for this webhook." field="custom_domain" error={error}>
      <input id="webhook-domain" className="dmono" maxLength={512} placeholder="https://hooks.mybrand.com" autoComplete="off" spellCheck={false} disabled={busy}
        value={draft.custom_domain} onChange={e => { const custom_domain = e.currentTarget.value; setDraft(d => ({ ...d, custom_domain })); }} />
    </Field>
    <Field label="Signing secret (optional)" hint="Leave blank with Generate secret checked to create one automatically." field="secret" error={error}>
      <input id="webhook-secret" type="password" maxLength={512} placeholder="Paste a shared secret or leave blank" autoComplete="off" spellCheck={false} disabled={busy}
        value={draft.secret} onChange={e => { const secret = e.currentTarget.value; setDraft(d => ({ ...d, secret })); }} />
    </Field>
    {draft.secret.trim() === "" && <label className="dline" style={{ fontSize: 13, color: "var(--fg)", cursor: "pointer" }}>
      <input type="checkbox" checked={draft.generate_secret} disabled={busy}
        onChange={e => { const generate_secret = e.currentTarget.checked; setDraft(d => ({ ...d, generate_secret })); }} />
      <span>Generate a signing secret automatically</span>
    </label>}
    <Field label="Instructions (optional)" hint="Tell the assistant how to handle incoming deliveries." field="prompt" error={error}>
      <textarea id="webhook-prompt" rows={2} maxLength={2000} placeholder="Summarize failed builds and alert me immediately" disabled={busy}
        value={draft.prompt} onChange={e => { const prompt = e.currentTarget.value; setDraft(d => ({ ...d, prompt })); }} />
    </Field>
    {bots.length > 0 && <div className="dfield">
      <label className="dlabel" htmlFor="webhook-bot">Run as</label>
      <select id="webhook-bot" disabled={busy} value={draft.bot_id ?? ""}
        onChange={e => { const bot_id = e.currentTarget.value || null; setDraft(d => ({ ...d, bot_id })); }}>
        <option value="">Thingy (default)</option>
        {bots.map(b => <option key={b.id} value={b.id}>{b.name}{b.enabled ? "" : " (disabled)"}</option>)}
      </select>
    </div>}
    {error?.field === "form" && <div className="derr" role="alert">{error.message}</div>}
    <div className="dline">{busy ? <span className="dmuted"><Spinner /> Creating…</span> : <button type="submit" className="dbtn pri">Add webhook</button>}</div>
  </form>;
}

type CardMode = { kind: "view" } | { kind: "edit"; draft: EditWebhookDraft } | { kind: "delete" };

function WebhookCard({ webhook, bots, update }: { webhook: Webhook; bots: Bot[]; update: StateEdit }) {
  const [mode, setMode] = useState<CardMode>({ kind: "view" });
  const [error, setError] = useState<WebhookError | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);

  const close = () => { setMode({ kind: "view" }); setError(null); };

  const copyUrl = async () => {
    try {
      await navigator.clipboard.writeText(webhook.url);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable.
    }
  };

  const toggleEnabled = async () => {
    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<Webhook>("update_webhook", {
        id: webhook.id,
        name: null,
        custom_domain: null,
        clear_custom_domain: false,
        secret: null,
        clear_secret: false,
        prompt: null,
        clear_prompt: false,
        enabled: !webhook.enabled,
      });
      update(prev => withSavedWebhook(prev, saved));
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  const saveEdit = async (draft: EditWebhookDraft) => {
    const checked = checkEdit(webhook, draft);
    if (checked.kind === "invalid") { setError(checked.error); return; }
    if (checked.kind === "unchanged") { close(); return; }

    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<Webhook>("update_webhook", {
        ...checked.request,
        botId: checked.request.bot_id ?? null,
        clearBot: checked.request.clear_bot ?? false,
      });
      update(prev => withSavedWebhook(prev, saved));
      close();
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke("delete_webhook", { id: webhook.id });
      update(prev => withoutWebhook(prev, webhook.id));
    } catch (e) { setError(refusal(e)); setBusy(false); }
  };

  const statusText = [
    webhook.enabled ? "Enabled" : "Disabled",
    webhook.has_secret ? "Signed" : "Unsigned",
    webhook.last_triggered_at !== null ? `Last hit ${formatDate(webhook.last_triggered_at)}` : "Never triggered",
  ].join(" · ");

  return <div className="dcard dsecret" role="group" aria-label={webhook.name}>
    <div className="head"><span className="tt"><b>{webhook.name}</b><small>{statusText}</small></span></div>
    <div className="kv"><span>URL</span><span className="dmono">{webhook.url}</span></div>
    {webhook.custom_domain && <div className="kv"><span>Custom domain</span><span className="dmono">{webhook.custom_domain}</span></div>}
    {webhook.bot_id && <div className="kv"><span>Bot</span><span>{bots.find(b => b.id === webhook.bot_id)?.name ?? webhook.bot_id}</span></div>}
    {webhook.prompt && <div className="kv"><span>Instructions</span><span>{webhook.prompt}</span></div>}
    {mode.kind === "edit" && <EditForm draft={mode.draft} bots={bots} hasSecret={webhook.has_secret} busy={busy} error={error}
      change={draft => setMode({ kind: "edit", draft })} save={() => void saveEdit(mode.draft)} cancel={close} />}
    {mode.kind !== "edit" && error?.field === "form" && <div className="derr dsecret-note" role="alert">{error.message}</div>}
    {mode.kind === "view" && <div className="acts">
      <button type="button" className="dbtn small" onClick={() => void copyUrl()}>{copied ? "Copied" : "Copy URL"}</button>
      <button type="button" className="dbtn small" disabled={busy} onClick={() => void toggleEnabled()}>{webhook.enabled ? "Disable" : "Enable"}</button>
      <button type="button" className="dbtn small" disabled={busy} onClick={() => setMode({
        kind: "edit",
        draft: {
          name: webhook.name,
          custom_domain: webhook.custom_domain ?? "",
          secret: "",
          clear_secret: false,
          prompt: webhook.prompt ?? "",
          bot_id: webhook.bot_id ?? null,
        },
      })}>Edit</button>
      <button type="button" className="dbtn warn small" disabled={busy} onClick={() => { setError(null); setMode({ kind: "delete" }); }}>Delete</button>
    </div>}
    {mode.kind === "delete" && <div className="acts">
      <span className="dmuted">Delete {webhook.name}? Its URL will stop working.</span>
      {busy ? <span className="dmuted"><Spinner /> Deleting…</span> : <>
        <button type="button" className="dbtn quiet small" onClick={close}>Cancel</button>
        <button type="button" className="dbtn warn small" onClick={() => void remove()}>Delete</button>
      </>}
    </div>}
  </div>;
}

function EditForm({ draft, bots, hasSecret, busy, error, change, save, cancel }: {
  draft: EditWebhookDraft; bots: Bot[]; hasSecret: boolean; busy: boolean; error: WebhookError | null;
  change: (draft: EditWebhookDraft) => void; save: () => void; cancel: () => void;
}) {
  return <form className="dform" onSubmit={e => { e.preventDefault(); save(); }}>
    <Field label="Name" hint={null} field="name" error={error}>
      <input maxLength={120} disabled={busy} value={draft.name}
        onChange={e => change({ ...draft, name: e.currentTarget.value })} />
    </Field>
    <Field label="Custom domain" hint="Clear to fall back to the server public URL." field="custom_domain" error={error}>
      <input className="dmono" maxLength={512} placeholder="https://hooks.mybrand.com" spellCheck={false} disabled={busy}
        value={draft.custom_domain} onChange={e => change({ ...draft, custom_domain: e.currentTarget.value })} />
    </Field>
    <Field label="New signing secret" hint="Leave blank to keep the existing secret." field="secret" error={error}>
      <input type="password" maxLength={512} placeholder="Replace secret" autoComplete="off" spellCheck={false} disabled={busy || draft.clear_secret}
        value={draft.secret} onChange={e => change({ ...draft, secret: e.currentTarget.value })} />
    </Field>
    {hasSecret && <label className="dline" style={{ fontSize: 13, color: "var(--fg)", cursor: "pointer" }}>
      <input type="checkbox" checked={draft.clear_secret} disabled={busy}
        onChange={e => change({ ...draft, clear_secret: e.currentTarget.checked, secret: e.currentTarget.checked ? "" : draft.secret })} />
      <span>Remove signing secret</span>
    </label>}
    <Field label="Instructions" hint={null} field="prompt" error={error}>
      <textarea rows={2} maxLength={2000} disabled={busy} value={draft.prompt}
        onChange={e => change({ ...draft, prompt: e.currentTarget.value })} />
    </Field>
    {bots.length > 0 && <div className="dfield">
      <label className="dlabel">Run as</label>
      <select disabled={busy} value={draft.bot_id ?? ""}
        onChange={e => change({ ...draft, bot_id: e.currentTarget.value || null })}>
        <option value="">Thingy (default)</option>
        {bots.map(b => <option key={b.id} value={b.id}>{b.name}{b.enabled ? "" : " (disabled)"}</option>)}
      </select>
    </div>}
    {error?.field === "form" && <div className="derr" role="alert">{error.message}</div>}
    <div className="acts">
      {busy ? <span className="dmuted"><Spinner /> Saving…</span> : <>
        <button type="button" className="dbtn quiet small" onClick={cancel}>Cancel</button>
        <button type="submit" className="dbtn pri small">Save</button>
      </>}
    </div>
  </form>;
}

function Field({ label, hint, field, error, children }: {
  label: string; hint: string | null; field: WebhookField; error: WebhookError | null; children: ReactNode;
}) {
  const wrong = error?.field === field ? error.message : null;
  return <label className={`dfield${wrong === null ? "" : " err"}`}>
    <span>{label}</span>
    {children}
    {(wrong ?? hint) !== null && <small className="note" role={wrong === null ? undefined : "alert"}>{wrong ?? hint}</small>}
  </label>;
}

function formatDate(ms: number): string {
  return new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}
