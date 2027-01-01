import { useEffect, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Icon } from "../ui/icons.tsx";
import { Dropdown } from "../ui/dropdown.tsx";
import type { SessionSummary } from "../chat/chats.ts";
import { CopyAction, FormEnd, FormRow, IconAction, Segments, Spinner } from "../ui/kit.tsx";
import { cachedBots, loadBotsCache } from "../lists/bots.ts";
import type { Bot } from "../lists/bots-state.ts";
import type { CloudflareState } from "./cloudflare-state.ts";
import {
  checkCreate, checkEdit, deliveryOf, checkPublicUrl, enabledRequest, normalizeUrl, outcomeText, refusal, withPage, withPublicUrl, withSavedWebhook, withoutWebhook,
  type CallLog, type CreatedWebhook, type Delivery, type Signing, type UpdateWebhookRequest, type Webhook, type WebhookCalls, type WebhookDraft, type WebhookError, type WebhooksState,
} from "./webhooks-state.ts";

type StateEdit = (edit: (state: WebhooksState) => WebhooksState) => void;

/// The signing choices a form offers, in order.
type SigningOptions = readonly (readonly [Signing["kind"], string])[];

const HANDLING = [["agent", "Thingy reads it"], ["post", "Post to chat"]] as const;
const CHATS = [["same_chat", "Same chat"], ["new_chat", "New chat each time"]] as const;
/// Dropdown choices that are no bot or chat id.
const THINGY = "thingy", NEW_CHAT = "new";

const NEW_SIGNING: SigningOptions = [["generate", "Generate"], ["own", "Paste"], ["none", "None"]];
const SIGNED: SigningOptions = [["keep", "Keep"], ["own", "Replace"], ["none", "Remove"]];
const UNSIGNED: SigningOptions = [["keep", "None"], ["own", "Paste"]];

const EMPTY: WebhookDraft = { name: "", custom_domain: "", signing: { kind: "generate" }, prompt: "", bot_id: null, delivery: { kind: "agent" } };

/// A server from before posting to a chat keeps the webhook but drops that part.
const OLD_SERVER = "Update the server to post to a chat.";

/// Settings > Webhooks: the server's public URL, the user's webhooks, and a form to add one,
/// open from the start when there are none.
export function WebhooksView({ state, update, openCloudflare, startAdding }: { state: WebhooksState; update: StateEdit; openCloudflare(): void; startAdding: boolean }) {
  const [revealed, setRevealed] = useState<{ name: string; secret: string } | null>(null);
  const [adding, setAdding] = useState(startAdding);
  const [bots, setBots] = useState<Bot[]>(() => cachedBots());
  const [cloudflare, setCloudflare] = useState<CloudflareState | null>(null);
  useEffect(() => { void loadBotsCache().then(setBots); }, []);
  // Publishing on the Cloudflare page changes the public URL, so both are read again here.
  useEffect(() => {
    let live = true;
    invoke<CloudflareState | null>("get_cloudflare").then(next => { if (live) setCloudflare(next); }, e => console.warn(e));
    invoke<WebhooksState | null>("list_webhooks").then(next => { if (live && next !== null) update(() => next); }, e => console.warn(e));
    return () => { live = false; };
    // Once each time the page opens; `update` is a new function on every draw.
  }, []);
  const [chats, setChats] = useState<SessionSummary[]>([]);
  // Saving can make a chat, so they are read again when the webhooks change.
  useEffect(() => {
    let live = true;
    invoke<SessionSummary[] | null>("list_sessions").then(next => { if (live && next !== null) setChats(next.filter(chat => !chat.archived)); }, e => console.warn(e));
    return () => { live = false; };
  }, [state.webhooks]);
  const none = state.webhooks.length === 0;

  const created = (made: CreatedWebhook) => {
    setAdding(false);
    if (made.generated_secret !== null) setRevealed({ name: made.webhook.name, secret: made.generated_secret });
  };

  return <>
    <div className="dmuted dmodels-intro">Other services can send events to a webhook. Thingy reads each one and follows up, or posts it to a chat as it is.</div>
    <h3 className="dsec-title">Server</h3>
    {/* Drawn anew when the address changes, to show it. */}
    <PublicUrlForm key={state.public_url ?? ""} state={state} update={update} cloudflare={cloudflare} openCloudflare={openCloudflare} />
    <div className="dsec-title dsplit"><h3>{none ? "Add a webhook" : "Your webhooks"}</h3>{!none && !adding && <IconAction icon="plus" label="Add a webhook" disabled={false} run={() => setAdding(true)} />}</div>
    {revealed && <NewSecret name={revealed.name} secret={revealed.secret} dismiss={() => setRevealed(null)} />}
    {(none || adding) && <AddForm bots={bots} chats={chats} update={update} close={none ? null : () => setAdding(false)} created={created} />}
    {!none && <div className="dfrows new">{state.webhooks.map(webhook => <WebhookRow key={webhook.id} webhook={webhook} bots={bots} chats={chats} update={update} />)}</div>}
  </>;
}

/// Where the server listens, and the public URL its webhooks and share links start with. Save shows once it changed.
/// Cloudflare sets the URL while it publishes the server.
function PublicUrlForm({ state, update, cloudflare, openCloudflare }: { state: WebhooksState; update: StateEdit; cloudflare: CloudflareState | null; openCloudflare(): void }) {
  const [value, setValue] = useState(state.public_url ?? "");
  const [error, setError] = useState<WebhookError | null>(null);
  const [busy, setBusy] = useState(false);
  const changed = normalizeUrl(value) !== state.public_url;
  const published = (cloudflare?.published ?? null) !== null;

  const save = async () => {
    const checked = checkPublicUrl(value, state.public_url);
    if (checked.kind !== "send") { setError(checked.kind === "invalid" ? checked.error : null); return; }

    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<string | null>("set_public_url", { url: checked.request });
      update(prev => withPublicUrl(prev, saved));
      setValue(saved ?? "");
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dfrows new" aria-label="Public URL" onSubmit={e => { e.preventDefault(); void save(); }}>
    <FormRow title="Public URL" id="webhook-public-url" error={mistake(error, "public_url")} note={published ? "Set by Cloudflare publishing. Stop publishing to change it." : "Webhooks and share links start with it. Share links need https."}>
      <input id="webhook-public-url" className="url" maxLength={512} placeholder="https://hooks.example.com" autoComplete="off" spellCheck={false} disabled={busy || published}
        value={value} onChange={e => setValue(e.currentTarget.value)} />
    </FormRow>
    {state.http_listen !== null && <FormRow title="Listens on" id={null} error="" note={null}><span className="dmono dfrow-text">{state.http_listen}</span></FormRow>}
    {cloudflare !== null && <FormRow title="Cloudflare" id={null} error="" note={published ? null : "Have a domain on Cloudflare? Thingy can set up the address for you."}><button type="button" className="dbtn small" onClick={openCloudflare}>Open Cloudflare</button></FormRow>}
    {(changed || busy) && <FormEnd submit="Save" busy={busy ? "Saving…" : null} ready={true} error={mistake(error, "form")} cancel={() => { setValue(state.public_url ?? ""); setError(null); }} />}
  </form>;
}

/// A generated signing secret, which the server sends only once.
function NewSecret({ name, secret, dismiss }: { name: string; secret: string; dismiss(): void }) {
  return <div className="dfrows new" role="status">
    <div className="dsecret-top">
      <Icon name="key" size={16} />
      <span className="tt"><b>Signing secret for {name}</b><small>Shown once. Copy it into the service that sends the events.</small><span className="dmono">{secret}</span></span>
      <CopyAction label="Copy secret" text={secret} />
      <IconAction icon="x" label="Dismiss" disabled={false} run={dismiss} />
    </div>
  </div>;
}

function AddForm({ bots, chats, update, close, created }: { bots: Bot[]; chats: SessionSummary[]; update: StateEdit; close: (() => void) | null; created(made: CreatedWebhook): void }) {
  const [draft, setDraft] = useState<WebhookDraft>(EMPTY);
  const [error, setError] = useState<WebhookError | null>(null);
  const [busy, setBusy] = useState(false);

  const add = async () => {
    const checked = checkCreate(draft);
    if (checked.kind !== "send") { setError(checked.kind === "invalid" ? checked.error : null); return; }

    setBusy(true);
    setError(null);
    try {
      const made = await invoke<CreatedWebhook>("create_webhook", { ...checked.request });
      if (checked.request.post !== null && !made.webhook.post) {
        await invoke("delete_webhook", { id: made.webhook.id });
        throw new Error(OLD_SERVER);
      }
      update(prev => withSavedWebhook(prev, made.webhook));
      setDraft(EMPTY);
      created(made);
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  return <form className="dfrows new" aria-label="Add a webhook" onSubmit={e => { e.preventDefault(); void add(); }}>
    <WebhookFields id="webhook" draft={draft} signing={NEW_SIGNING} bots={bots} chats={chats} busy={busy} error={error} focus={close !== null} change={setDraft} />
    <FormEnd submit="Add webhook" busy={busy ? "Adding…" : null} ready={true} error={mistake(error, "form")} cancel={close} />
  </form>;
}

/// What a webhook's row shows below its name: nothing more, its log, its edit form,
/// or the question before it is deleted.
type RowMode = { kind: "view" } | { kind: "log" } | { kind: "edit"; draft: WebhookDraft } | { kind: "delete" };

/// One webhook: its name, URL and state, with Copy, Log, Edit, Delete and whether it is on.
function WebhookRow({ webhook, bots, chats, update }: { webhook: Webhook; bots: Bot[]; chats: SessionSummary[]; update: StateEdit }) {
  const [mode, setMode] = useState<RowMode>({ kind: "view" });
  const [error, setError] = useState<WebhookError | null>(null);
  const [busy, setBusy] = useState(false);
  const close = () => { setMode({ kind: "view" }); setError(null); };

  const send = async (request: UpdateWebhookRequest) => {
    setBusy(true);
    setError(null);
    try {
      const saved = await invoke<Webhook>("update_webhook", { ...request });
      update(prev => withSavedWebhook(prev, saved));
      if (request.post !== null && !saved.post) throw new Error(OLD_SERVER);
      close();
    } catch (e) { setError(refusal(e)); }
    finally { setBusy(false); }
  };

  const save = (draft: WebhookDraft) => {
    const checked = checkEdit(webhook, draft);
    if (checked.kind === "invalid") { setError(checked.error); return; }
    if (checked.kind === "unchanged") { close(); return; }
    void send(checked.request);
  };

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke("delete_webhook", { id: webhook.id });
      update(prev => withoutWebhook(prev, webhook.id));
    } catch (e) { setError(refusal(e)); setBusy(false); }
  };

  const edit = () => {
    setError(null);
    setMode({ kind: "edit", draft: { name: webhook.name, custom_domain: webhook.custom_domain ?? "", signing: { kind: "keep" }, prompt: webhook.prompt ?? "", bot_id: webhook.bot_id, delivery: deliveryOf(webhook) } });
  };

  const facts = [
    webhook.has_secret ? "Signed" : "Unsigned",
    webhook.last_triggered_at === null ? "Never triggered" : `Last hit ${formatDate(webhook.last_triggered_at)}`,
    ...postsTo(deliveryOf(webhook), chats),
    ...webhook.bot_id === null ? [] : [`Runs as ${bots.find(bot => bot.id === webhook.bot_id)?.name ?? webhook.bot_id}`],
  ].join(" · ");

  return <div className="dsecret-row" role="group" aria-label={webhook.name}>
    <div className="dsecret-top">
      <Icon name="webhook" size={16} />
      <span className="tt"><b>{webhook.name}</b><small className="dmono">{webhook.url}</small><small>{facts}</small></span>
      {(mode.kind === "view" || mode.kind === "log") && <>
        <CopyAction label="Copy URL" text={webhook.url} />
        <IconAction icon={mode.kind === "log" ? "x" : "scroll"} label={mode.kind === "log" ? "Hide calls" : "Show calls"} disabled={busy} run={() => { setError(null); setMode({ kind: mode.kind === "log" ? "view" : "log" }); }} />
        <IconAction icon="edit" label="Edit" disabled={busy} run={edit} />
        <IconAction icon="remove" label="Delete" disabled={busy} run={() => { setError(null); setMode({ kind: "delete" }); }} />
        <button type="button" className="dswitch" role="switch" aria-label={`Use ${webhook.name}`} aria-checked={webhook.enabled} disabled={busy} onClick={() => void send(enabledRequest(webhook, !webhook.enabled))} />
      </>}
    </div>
    {mode.kind !== "edit" && webhook.prompt !== null && <div className="dmuted dsecret-under dhook-prompt" title={webhook.prompt}>{webhook.prompt}</div>}
    {(mode.kind === "view" || mode.kind === "log") && error && <div className="derr dsecret-under" role="alert">{error.message}</div>}
    {mode.kind === "log" && <CallsLog id={webhook.id} />}
    {mode.kind === "edit" && <form className="dsecret-edit" aria-label={`Edit ${webhook.name}`} onSubmit={e => { e.preventDefault(); save(mode.draft); }}>
      <WebhookFields id={`webhook-${webhook.id}`} draft={mode.draft} signing={webhook.has_secret ? SIGNED : UNSIGNED} bots={bots} chats={chats} busy={busy} error={error} focus={true} change={draft => setMode({ kind: "edit", draft })} />
      <FormEnd submit="Save" busy={busy ? "Saving…" : null} ready={true} error={mistake(error, "form")} cancel={close} />
    </form>}
    {mode.kind === "delete" && <div className="dfrows-end">
      <span className={error ? "derr" : "dmuted"} role={error ? "alert" : undefined}>{error?.message ?? `Delete ${webhook.name}? Its URL will stop working.`}</span>
      {busy ? <span className="dmuted"><Spinner /> Deleting…</span> : <>
        <button type="button" className="dbtn quiet small" onClick={close}>Cancel</button>
        <button type="button" className="dbtn warn small" onClick={() => void remove()}>Delete</button>
      </>}
    </div>}
  </div>;
}

/// Who called a webhook in the last 7 days, newest first, a page at a time.
function CallsLog({ id }: { id: string }) {
  const [log, setLog] = useState<CallLog>({ kind: "loading" });
  const [older, setOlder] = useState<{ busy: boolean; error: string }>({ busy: false, error: "" });
  const [open, setOpen] = useState<number | null>(null);

  useEffect(() => {
    let live = true;
    invoke<WebhookCalls | null>("list_webhook_calls", { id, before: null }).then(
      page => { if (live) setLog(shown => withPage(shown, page)); },
      error => { if (live) setLog({ kind: "failed", message: refusal(error).message }); },
    );
    return () => { live = false; };
  }, [id]);

  const showOlder = async (before: number) => {
    setOlder({ busy: true, error: "" });
    try {
      const page = await invoke<WebhookCalls | null>("list_webhook_calls", { id, before });
      setLog(shown => withPage(shown, page));
      setOlder({ busy: false, error: "" });
    } catch (error) { setOlder({ busy: false, error: refusal(error).message }); }
  };

  if (log.kind === "loading") return <div className="dmuted dsecret-under" role="status"><Spinner /> Reading the calls…</div>;
  if (log.kind === "unsupported") return <div className="dmuted dsecret-under">Update the server to see the calls.</div>;
  if (log.kind === "failed") return <div className="derr dsecret-under" role="alert">{log.message}</div>;

  const last = log.calls.at(-1);
  if (last === undefined) return <div className="dmuted dsecret-under">No calls in the last 7 days.</div>;

  return <div className="dhook-calls">
    <ul aria-label="Calls in the last 7 days">{log.calls.map(call => {
      const expanded = open === call.id;
      const details = [call.event, call.agent].filter(part => part !== null).join(" · ");
      const cells = <>
        <time dateTime={new Date(call.at).toISOString()}>{formatTime(call.at)}</time>
        <span><b className="dmono">{call.address ?? "Unknown address"}</b>{details && <small>{details}</small>}</span>
        <span className={call.outcome === "accepted" ? "dhook-outcome dmuted" : "dhook-outcome derr"}>
          {outcomeText(call.outcome)}
          {call.payload !== null && <Icon name={expanded ? "caretUp" : "caretDown"} size={13} />}
        </span>
      </>;
      return <li key={call.id}>
        {call.payload !== null
          ? <button type="button" className="dhook-call-row" aria-expanded={expanded} onClick={() => setOpen(expanded ? null : call.id)}>{cells}</button>
          : <div className="dhook-call-row">{cells}</div>}
        {expanded && call.payload !== null && <pre className="dhook-payload dmono">{formatPayload(call.payload)}</pre>}
      </li>;
    })}</ul>
    <div className="dhook-end">
      <span className={older.error ? "derr" : "dmuted"} role={older.error ? "alert" : undefined}>{older.error || "Calls are kept for 7 days."}</span>
      {log.more && <button type="button" className="dbtn quiet small" disabled={older.busy} onClick={() => void showOlder(last.id)}>{older.busy ? "Reading…" : "Show older"}</button>}
    </div>
  </div>;
}

/// The fields of the add and edit forms.
function WebhookFields({ id, draft, signing, bots, chats, busy, error, focus, change }: { id: string; draft: WebhookDraft; signing: SigningOptions; bots: Bot[]; chats: SessionSummary[]; busy: boolean; error: WebhookError | null; focus: boolean; change(draft: WebhookDraft): void }) {
  const own = draft.signing.kind === "own" ? draft.signing : null;
  const agent = draft.delivery.kind === "agent";
  const handle = (kind: "agent" | "post") => change({ ...draft, delivery: kind === "agent" ? { kind } : { kind: "same_chat", chat: null } });
  const pick = (kind: Signing["kind"]) => change({ ...draft, signing: kind === "own" ? { kind, secret: "" } : { kind } });

  return <>
    <FormRow title="Name" id={`${id}-name`} error={mistake(error, "name")} note={null}>
      <input id={`${id}-name`} maxLength={120} placeholder="GitHub Deploy" autoComplete="off" autoFocus={focus} disabled={busy}
        value={draft.name} onChange={e => change({ ...draft, name: e.currentTarget.value })} />
    </FormRow>
    <FormRow title="Each call" id={null} error="" note={agent ? null : "No AI. Markdown shows as Markdown, JSON as code. With a signing secret it shows like a reply; without one, links show their address and pictures wait for a click."}>
      <Segments title="Each call" options={HANDLING} value={agent ? "agent" : "post"} disabled={() => busy} pick={handle} />
    </FormRow>
    {draft.delivery.kind !== "agent" && <FormRow title="Chat" id={null} error="" note={null}>
      <Segments title="Chat" options={CHATS} value={draft.delivery.kind} disabled={() => busy}
        pick={kind => change({ ...draft, delivery: kind === "same_chat" ? { kind, chat: null } : { kind } })} />
    </FormRow>}
    {draft.delivery.kind === "same_chat" && <FormRow title="Post in" id={null} error="" note={null}>
      <Dropdown label="Post in" className="dfrow-drop" placement="bottom start" disabled={busy}
        options={[{ id: NEW_CHAT, label: "New empty chat" }, ...chats.map(chat => ({ id: chat.id, label: chat.title || "New chat" }))]}
        value={draft.delivery.chat ?? NEW_CHAT} onChange={chat => change({ ...draft, delivery: { kind: "same_chat", chat: chat === NEW_CHAT ? null : chat } })} />
    </FormRow>}
    {agent && <FormRow title="Instructions" id={`${id}-prompt`} error={mistake(error, "prompt")} note={null}>
      <textarea id={`${id}-prompt`} rows={1} maxLength={2000} placeholder="Optional, such as: summarize failed builds and alert me" disabled={busy}
        value={draft.prompt} onChange={e => change({ ...draft, prompt: e.currentTarget.value })} />
    </FormRow>}
    <FormRow title="Signing secret" id={null} error={own ? "" : mistake(error, "secret")} note={draft.signing.kind === "generate" ? "Shown once, after you add the webhook." : null}>
      <Segments title="Signing secret" options={signing} value={draft.signing.kind} disabled={() => busy} pick={pick} />
    </FormRow>
    {own && <FormRow title="Secret" id={`${id}-secret`} error={mistake(error, "secret")} note={null}>
      <input id={`${id}-secret`} type="password" maxLength={512} placeholder="Paste the secret" autoComplete="off" spellCheck={false} disabled={busy}
        value={own.secret} onChange={e => change({ ...draft, signing: { kind: "own", secret: e.currentTarget.value } })} />
    </FormRow>}
    <FormRow title="Custom domain" id={`${id}-domain`} error={mistake(error, "custom_domain")} note={null}>
      <input id={`${id}-domain`} className="url" maxLength={512} placeholder="Optional, in place of the public URL" autoComplete="off" spellCheck={false} disabled={busy}
        value={draft.custom_domain} onChange={e => change({ ...draft, custom_domain: e.currentTarget.value })} />
    </FormRow>
    {agent && bots.length > 0 && <FormRow title="Run as" id={null} error="" note={null}>
      <Dropdown label="Run as" className="dfrow-drop" placement="bottom start" disabled={busy}
        options={[{ id: THINGY, label: "Thingy" }, ...bots.map(bot => ({ id: bot.id, label: bot.enabled ? bot.name : `${bot.name} (disabled)` }))]}
        value={draft.bot_id ?? THINGY} onChange={bot => change({ ...draft, bot_id: bot === THINGY ? null : bot })} />
    </FormRow>}
  </>;
}

/// Where a webhook that posts sends its calls, as its row says it.
function postsTo(delivery: Delivery, chats: SessionSummary[]): string[] {
  switch (delivery.kind) {
    case "agent": return [];
    case "new_chat": return ["Posts to a new chat each time"];
    case "same_chat": return [`Posts to ${chats.find(chat => chat.id === delivery.chat)?.title || "one chat"}`];
  }
}

/// The mistake on `field`, or nothing.
function mistake(error: WebhookError | null, field: WebhookError["field"]): string {
  return error?.field === field ? error.message : "";
}

function formatDate(ms: number): string {
  return new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit" });
}

function formatPayload(raw: string): string {
  try { return JSON.stringify(JSON.parse(raw), null, 2); }
  catch { return raw; }
}
