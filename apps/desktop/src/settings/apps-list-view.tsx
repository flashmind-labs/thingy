import { appLogo } from "../chat/approvals.ts";
import { Spinner } from "../ui/kit.tsx";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import type { ReactNode } from "react";
import { useLayoutEffect, useState, type KeyboardEvent } from "react";
import { Icon } from "../ui/icons.tsx";
import { plural } from "../ui/format.ts";
import { MAC } from "./app-permissions-view.tsx";
import { rayfishOffered, type RayfishState } from "./rayfish-state.ts";
import { RayfishRow } from "./rayfish-view.tsx";
import type { AddFields, App, AppAccount, ComposioIntegration, ConnectError, McpRefresh, McpServer, TelegramLogin } from "./apps.ts";
import { appRefreshKey } from "./apps.ts";
import { AUTH_CHOICES, addRow, availableSuggestedApps, chooseAuth, editRow, parseAuthChoice, removeRow, serverIcon, serverSubtitle, type AddDraft, type AuthDraft, type FormField, type PairRow, type ProxyDraft, type SuggestedApp } from "./mcp-add-state.ts";

/// A mistake shown on the field it belongs to; `form` is one the server sent back.
/// A change to a form's draft, made to the draft as it is when the change lands, since inputs
/// keep their own text and the form is not drawn again for each key.
export type Edit<T> = (current: T) => T;

export type FormError = { field: FormField | "form"; message: string } | null;

interface Props {
  apps: App[] | null; accounts: Record<string, AppAccount[]>; error: string; connecting: string | null; connectError: ConnectError | null;
  servers: McpServer[] | null; waiting: string | null; busy: string | null; adding: boolean; addError: FormError; draft: AddDraft; fields: AddFields;
  /// Takes the add form as typed; `redraw` when a choice or a row changed rather than text.
  changeDraft(edit: Edit<AddDraft>, redraw: boolean): void;
  /// Apps and servers whose tools are being read again, or failed to be, by key.
  refresh: ReadonlyMap<string, McpRefresh>; refreshApp(slug: string): void; refreshServer(id: string): void; refreshAll(): void;
  add(): void; startAdd(): void; cancelAdd(): void; cancelServer(): void; connectServer(id: string): void; removeServer(id: string): void; openServer(id: string): void;
  connectApp(slug: string): void; connectSuggested(slug: string): void; openApp(slug: string): void; cancelApp(): void;
  /// This Mac, when the app runs on one.
  mac: App | null;
  /// The user's Rayfish networks; null when the server is too old to have them.
  rayfish: RayfishState | null; openRayfish(): void;
  /// Composio Platform integration configuration.
  composio: ComposioIntegration | null;
  composioOpen: boolean;
  composioKey: string;
  composioBusy: boolean;
  composioError: string;
  openComposio(): void;
  cancelComposio(): void;
  changeComposioKey(value: string): void;
  saveComposioKey(): void;
  removeComposioKey(): void;
  /// Live search across Composio apps.
  appQuery: string;
  searchResults: App[] | null;
  searching: boolean;
  searchError: string;
  changeAppQuery(query: string): void;
  telegramLogin: TelegramLogin | null;
  changeTelegramLogin(edit: Edit<TelegramLogin>): void;
  submitTelegramLogin(): void;
  cancelTelegramLogin(): void;
}
/// An app's logo, or a plain mark when it has none or it does not load.
export function AppLogo({ app }: { app: App }) {
  const [failed, setFailed] = useState<string | null>(null), url = appLogo(app);
  return url && failed !== url ? <img className="dalogo" src={url} alt="" onError={() => setFailed(url)} /> : <span className="dalogo"><Icon name={app.slug === MAC ? "laptop" : "app"} size={16} /></span>;
}
/// The icon of a server's site, or a plug when it has none or it does not load.
export function ServerIcon({ server }: { server: McpServer }) {
  const [failed, setFailed] = useState<string | null>(null), url = serverIcon(server);
  return url && failed !== url ? <img className="dalogo" src={url} alt="" onError={() => setFailed(url)} /> : <span className="dalogo"><Icon name="plug" size={16} /></span>;
}
function Chevron() { return <span className="dmuted"><Icon name="chev" /></span>; }
function Waiting({ cancel }: { cancel: () => void }) { return <><span className="dmuted"><Spinner /> Waiting for browser…</span><button className="dbtn quiet" onClick={e => { e.stopPropagation(); cancel(); }}>Cancel</button></>; }
function openOnKey(event: KeyboardEvent<HTMLElement>, action: () => void) { if (event.target === event.currentTarget && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); action(); } }
export function TelegramLoginForm({ login, change, submit, cancel }: { login: TelegramLogin; change(edit: Edit<TelegramLogin>): void; submit(): void; cancel(): void }) {
  return <form className="dform dmcp" data-telegram-login={login.stage} onSubmit={e => { e.preventDefault(); submit(); }}>
    {login.stage === "phone" && <label className={`dfield${login.error ? " err" : ""}`}>
      <span>{login.error || "Telegram phone number"}</span>
      <input id="tg-phone" type="tel" autoComplete="tel" spellCheck={false} maxLength={32}
        placeholder="+15550001111" value={login.phone} disabled={login.busy} autoFocus
        onChange={e => { const phone = e.currentTarget.value; change(l => ({ ...l, phone, error: "" })); }}
        onKeyDown={e => { if (e.key === "Escape") cancel(); }} />
      <small className="note">Include your country code. Telegram will send a login code to your app.</small>
    </label>}
    {login.stage === "code" && <label className={`dfield${login.error ? " err" : ""}`}>
      <span>{login.error || `Login code sent to ${login.phone}`}</span>
      <input id="tg-code" type="text" inputMode="numeric" autoComplete="one-time-code" spellCheck={false} maxLength={16}
        placeholder="12345" value={login.code} disabled={login.busy} autoFocus
        onChange={e => { const code = e.currentTarget.value; change(l => ({ ...l, code, error: "" })); }}
        onKeyDown={e => { if (e.key === "Escape") cancel(); }} />
    </label>}
    {login.stage === "password" && <label className={`dfield${login.error ? " err" : ""}`}>
      <span>{login.error || "Two-factor password"}</span>
      <input id="tg-password" type="password" autoComplete="current-password" spellCheck={false} maxLength={256}
        placeholder="Enter 2FA password" value={login.password} disabled={login.busy} autoFocus
        onChange={e => { const password = e.currentTarget.value; change(l => ({ ...l, password, error: "" })); }}
        onKeyDown={e => { if (e.key === "Escape") cancel(); }} />
      {login.hint && <small className="note">Hint: {login.hint}</small>}
    </label>}
    <div className="dline">
      {login.busy
        ? <span className="dmuted"><Spinner /> {login.stage === "phone" ? "Sending code…" : "Signing in…"}</span>
        : <>
            <button type="submit" className="dbtn pri">{login.stage === "phone" ? "Send code" : "Sign in"}</button>
            <button type="button" className="dbtn quiet" onClick={cancel}>Cancel</button>
          </>}
    </div>
  </form>;
}

function AppRow({ app, p }: { app: App; p: Props }) {
  const accounts = p.accounts[app.slug], accountLine = accounts?.length ? accounts.map(a => a.address ?? `${app.name} account`).join(", ") : null;
  const open = () => p.openApp(app.slug);
  const refresh = p.refresh.get(appRefreshKey(app.slug)) ?? null;
  const failed = p.connecting !== app.slug && p.connectError?.slug === app.slug ? p.connectError.message : refresh?.kind === "failed" ? refresh.message : null;
  const showTgForm = app.kind === "telegram" && p.telegramLogin !== null;
  return <>
    <div className={`dappr${app.connected ? " on" : ""}`} data-open={app.connected ? app.slug : undefined} role={app.connected ? "button" : undefined} tabIndex={app.connected ? 0 : undefined} onClick={app.connected ? open : undefined} onKeyDown={app.connected ? e => openOnKey(e, open) : undefined}>
      <AppLogo app={app} /><span className="tt"><b>{app.name}</b>{failed ? <small className="derr" role="alert">{failed}</small> : <small>{app.connected && accountLine || app.description}</small>}</span>
      {p.connecting === app.slug ? <Waiting cancel={p.cancelApp} /> : app.connected ? <>{app.tool_count != null ? <span className="dtag ok">{plural(app.tool_count, "tool", "tools")}</span> : <span className="dtag">Connected</span>}<RefreshButton name={app.name} refresh={refresh} run={() => p.refreshApp(app.slug)} /><Chevron /></> : !app.configured ? <span className="dmuted">Unavailable</span> : showTgForm ? null : <button className="dbtn pri" disabled={!!p.connecting} onClick={() => p.connectApp(app.slug)}>Connect</button>}
    </div>
    {showTgForm && p.telegramLogin && <TelegramLoginForm login={p.telegramLogin} change={p.changeTelegramLogin} submit={p.submitTelegramLogin} cancel={p.cancelTelegramLogin} />}
  </>;
}
function SuggestedAppRow({ app, p }: { app: SuggestedApp; p: Props }) {
  const [failedLogo, setFailedLogo] = useState<string | null>(null);
  const logo = appLogo({ slug: app.slug, logo_url: app.iconUrl });
  const busy = p.busy === `suggested:${app.slug}`;
  const failed = !busy && p.connectError?.slug === app.slug ? p.connectError.message : null;
  return <div className="dappr" data-suggested={app.slug}>
    {logo && failedLogo !== logo ? <img className="dalogo" src={logo} alt="" onError={() => setFailedLogo(logo)} /> : <span className="dalogo"><Icon name="app" size={16} /></span>}
    <span className="tt"><b>{app.name}</b>{failed ? <small className="derr" role="alert">{failed}</small> : <small>{app.description}</small>}</span>
    {busy ? <span className="dmuted"><Spinner /></span> : <button className="dbtn pri" disabled={!!p.busy || !!p.connecting} onClick={() => p.connectSuggested(app.slug)}>Connect</button>}
  </div>;
}
function ServerRow({ server, p }: { server: McpServer; p: Props }) {
  const openable = server.connected && p.waiting !== server.id && p.busy !== server.id, open = () => p.openServer(server.id);
  const refresh = p.refresh.get(server.id) ?? null, failed = refresh?.kind === "failed" ? refresh.message : null;
  return <div className={`dappr${openable ? " on" : ""}`} data-mopen={openable ? server.id : undefined} role={openable ? "button" : undefined} tabIndex={openable ? 0 : undefined} onClick={openable ? open : undefined} onKeyDown={openable ? e => openOnKey(e, open) : undefined}>
    <ServerIcon server={server} /><span className="tt"><b>{server.name}</b>{failed ? <small className="derr" role="alert">{failed}</small> : <small className={server.transport?.kind === "stdio" ? "dmono" : undefined}>{serverSubtitle(server)}</small>}</span>
    {p.waiting === server.id ? <Waiting cancel={p.cancelServer} /> : p.busy === server.id ? <span className="dmuted"><Spinner /></span> : server.connected ? <><span className="dtag ok">{plural(server.tools.length, "tool", "tools")}</span><RefreshButton name={server.name} refresh={refresh} run={() => p.refreshServer(server.id)} /><Chevron /></> : <><span className="dtag ask">{server.sign_in ? "Sign-in expired" : "Not connected"}</span><button className="dbtn pri" disabled={!!p.busy} onClick={() => p.connectServer(server.id)}>{server.sign_in ? "Sign in" : "Retry"}</button><button className="dbtn quiet warn" disabled={!!p.busy} onClick={() => p.removeServer(server.id)}>Remove</button></>}
  </div>;
}
/// Reads an app's or server's tools again; a spinner while it does.
export function RefreshButton({ name, refresh, run }: { name: string; refresh: McpRefresh | null; run(): void }) {
  const busy = refresh?.kind === "busy";
  return <button type="button" className="dbtn quiet small" aria-label="Refresh tools" title={`Read ${name}'s tools again`} aria-busy={busy} disabled={busy} onClick={e => { e.stopPropagation(); run(); }} onKeyDown={e => e.stopPropagation()}>{busy ? <Spinner /> : <Icon name="sync" size={13} />}</button>;
}
const PROXY_CHOICES = [["none", "None"], ["rayfish", "Rayfish"], ["custom", "Custom"]] as const;

/// What an HTTP server is reached through. Rayfish is offered on a server that has it, and for a
/// connection already on it. Typed text needs no redraw; another choice does.
export function ProxyChoice({ proxy, rayfish, openRayfish, oauth, error, busy, change }: { proxy: ProxyDraft; rayfish: RayfishState | null; openRayfish(): void; oauth: boolean; error: string; busy: boolean; change(proxy: ProxyDraft, redraw: boolean): void }) {
  const offered = PROXY_CHOICES.filter(([kind]) => kind !== "rayfish" || rayfishOffered(rayfish) || proxy.kind === "rayfish");
  const pick = (kind: ProxyDraft["kind"]) => change(kind === "custom" ? { kind, url: "" } : { kind }, true);

  return <>
    <div className={`dfield${error ? " err" : ""}`}><span>{error || "Proxy"}</span>
      <div className="dchips" role="radiogroup" aria-label="Proxy">{offered.map(([kind, label]) => <button key={kind} type="button" className="dchip" role="radio" aria-checked={proxy.kind === kind} aria-pressed={proxy.kind === kind} data-proxy={kind} disabled={busy || oauth && kind !== "none"} onClick={() => { if (proxy.kind !== kind) pick(kind); }}>{label}</button>)}</div>
      {oauth && <small className="note">Unavailable with OAuth.</small>}
      {!oauth && proxy.kind === "rayfish" && (rayfish?.networks.length === 0
        ? <small className="note">You are on no network yet. <button type="button" className="dlink" onClick={openRayfish}>Join a network first</button></small>
        : <small className="note">Reaches a machine on your networks by name, such as http://nas.home.ray:8000/mcp.</small>)}
    </div>
    {proxy.kind === "custom" && <label className="dfield"><span>Proxy URL</span>
      <input id="mproxy" type="text" inputMode="url" autoComplete="off" spellCheck={false} maxLength={8192}
        placeholder="https://proxy.example.com" defaultValue={proxy.url} disabled={busy}
        onChange={event => change({ kind: "custom", url: event.currentTarget.value }, false)} />
      <small className="note">HTTP, HTTPS or SOCKS5h.</small>
    </label>}
  </>;
}

function AddServer({ p }: { p: Props }) {
  const draft = p.draft, busy = p.busy === "new", error = p.addError, change = p.changeDraft;
  const http = draft.via === "http", first = http ? p.fields.url : p.fields.line;
  useLayoutEffect(() => { first.current?.focus(); }, [draft.via]);
  const top = error?.field === "form" || error?.field === (http ? "url" : "line") ? error.message : "";
  return <form className="dform dmcp" onSubmit={e => { e.preventDefault(); p.add(); }}>
    <div className="dfield"><span>Connect with</span><div className="dchips" role="radiogroup" aria-label="Connect with">{([["http", "URL (HTTP)"], ["stdio", "Command (stdio)"]] as const).map(([via, label]) => <button key={via} type="button" className="dchip" role="radio" aria-checked={draft.via === via} aria-pressed={draft.via === via} data-via={via} disabled={busy} onClick={() => change(d => ({ ...d, via }), true)}>{label}</button>)}</div></div>
    {http
      ? <label className={`dfield${top ? " err" : ""}`}><span>{top || "Server URL"}</span><input ref={p.fields.url} id="murl" className="url" maxLength={2000} placeholder="https://example.com/mcp" autoComplete="off" spellCheck={false} defaultValue={draft.url} onChange={e => { const url = e.currentTarget.value; change(d => ({ ...d, url }), false); }} disabled={busy} /></label>
      : <label className={`dfield${top ? " err" : ""}`}><span>{top || "Command"}</span><input ref={p.fields.line} id="mline" className="url" maxLength={8000} placeholder="npx -y @modelcontextprotocol/server-filesystem ~/Documents" autoComplete="off" spellCheck={false} defaultValue={draft.line} onChange={e => { const line = e.currentTarget.value; change(d => ({ ...d, line }), false); }} disabled={busy} /></label>}
    <label className="dfield"><span>Name</span><input ref={p.fields.name} id="mname" maxLength={60} placeholder="Team notes" autoComplete="off" spellCheck={false} defaultValue={draft.name} onChange={e => { const name = e.currentTarget.value; change(d => ({ ...d, name, nameTyped: true }), false); }} disabled={busy} /></label>
    {http && <ProxyChoice proxy={draft.proxy} rayfish={p.rayfish} openRayfish={p.openRayfish} oauth={draft.auth.choice === "oauth"} error={error?.field === "proxy" ? error.message : ""} busy={busy} change={(proxy, redraw) => change(d => ({ ...d, proxy }), redraw)} />}
    {http
      ? <AuthFields auth={draft.auth} error={error} busy={busy} prefix="m" change={(edit, redraw) => change(d => ({ ...d, auth: edit(d.auth) }), redraw)} />
      : <>
        <PairRows rows={draft.env} title="Environment variables" what="Variable" placeholder="API_KEY" add="Add variable" prefix="menv" error={error?.field === "env" ? error.message : ""} busy={busy} change={(edit, redraw) => change(d => ({ ...d, env: edit(d.env) }), redraw)} />
        <div className="dfield"><span>Runs on</span><div className="dchips" role="radiogroup" aria-label="Runs on">{([["mac", "This Mac"], ["server", "Thingy server"]] as const).map(([place, label]) => <button key={place} type="button" className="dchip" role="radio" aria-checked={draft.place === place} aria-pressed={draft.place === place} data-place={place} disabled={busy} onClick={() => change(d => ({ ...d, place }), true)}>{label}</button>)}</div>{draft.place === "mac" && <small className="note">Works only while this Mac is linked to Thingy.</small>}</div>
      </>}
    <div className="dline">{busy ? <span className="dmuted"><Spinner /> Connecting…</span> : <><button type="submit" className="dbtn pri">Add server<kbd><Icon name="ret" /></kbd></button><button type="button" className="dbtn quiet" onClick={p.cancelAdd}>Cancel</button></>}</div>
  </form>;
}

/// How an HTTP server signs in: the method, then the fields it needs. Secrets are password
/// inputs. Shared by the add form and a server's Change sign-in.
export function AuthFields({ auth, error, busy, prefix, change }: { auth: AuthDraft; error: FormError; busy: boolean; prefix: string; change(edit: Edit<AuthDraft>, redraw: boolean): void }) {
  const said = (field: FormField) => error?.field === field ? error.message : "";
  const secret = { type: "password", autoComplete: "off", spellCheck: false, maxLength: 8192, disabled: busy } as const;
  return <>
    <label className="dfield"><span>Auth</span><select id={`${prefix}auth`} value={auth.choice} disabled={busy} onChange={e => { const choice = parseAuthChoice(e.currentTarget.value); change(a => chooseAuth(a, choice), true); }}>{AUTH_CHOICES.map(item => <option key={item.choice} value={item.choice}>{item.label}</option>)}</select></label>
    {auth.choice === "oauth" && <small className="dmuted">Thingy opens the server's sign-in in your browser.</small>}
    {auth.choice === "bearer" && <label className={`dfield${said("token") ? " err" : ""}`}><span>{said("token") || "Token"}</span><input id={`${prefix}token`} {...secret} placeholder="Paste the token" defaultValue={auth.token} onChange={e => { const token = e.currentTarget.value; change(a => ({ ...a, token }), false); }} /></label>}
    {auth.choice === "headers" && <PairRows rows={auth.headers} title="Headers" what="Header" placeholder="X-API-Key" add="Add header" prefix={`${prefix}hdr`} error={said("headers")} busy={busy} change={(edit, redraw) => change(a => ({ ...a, headers: edit(a.headers) }), redraw)} />}
    {auth.choice === "basic" && <div className="dtwo">
      <label className={`dfield${said("user") ? " err" : ""}`}><span>{said("user") || "User"}</span><input id={`${prefix}user`} maxLength={500} autoComplete="off" spellCheck={false} disabled={busy} defaultValue={auth.user} onChange={e => { const user = e.currentTarget.value; change(a => ({ ...a, user }), false); }} /></label>
      <label className="dfield"><span>Password</span><input id={`${prefix}password`} {...secret} defaultValue={auth.password} onChange={e => { const password = e.currentTarget.value; change(a => ({ ...a, password }), false); }} /></label>
    </div>}
  </>;
}

/// Name and value rows, such as headers or environment variables, each with Remove.
function PairRows({ rows, title, what, placeholder, add, prefix, error, busy, change }: { rows: PairRow[]; title: string; what: string; placeholder: string; add: string; prefix: string; error: string; busy: boolean; change(edit: Edit<PairRow[]>, redraw: boolean): void }) {
  return <div className={`dfield dpairs${error ? " err" : ""}`} role="group" aria-label={title}><span>{error || title}</span>
    {rows.map((row, index) => <div className="dpair" key={row.id}>
      <input id={`${prefix}${row.id}n`} aria-label={`${what} ${index + 1} name`} className="url" maxLength={200} placeholder={placeholder} autoComplete="off" spellCheck={false} disabled={busy} defaultValue={row.name} onChange={e => { const text = e.currentTarget.value; change(current => editRow(current, row.id, "name", text), false); }} />
      <input id={`${prefix}${row.id}v`} aria-label={`${what} ${index + 1} value`} type="password" maxLength={8192} placeholder="Value" autoComplete="off" spellCheck={false} disabled={busy} defaultValue={row.value} onChange={e => { const text = e.currentTarget.value; change(current => editRow(current, row.id, "value", text), false); }} />
      <button type="button" className="dbtn quiet small" aria-label={`Remove ${what.toLowerCase()} ${index + 1}`} disabled={busy} onClick={() => change(current => removeRow(current, row.id), true)}><Icon name="x" size={12} /></button>
    </div>)}
    <div><button type="button" className="dbtn quiet small" disabled={busy} onClick={() => change(addRow, true)}>{add}</button></div>
  </div>;
}
function ConnectedHeader({ apps, servers, p }: { apps: readonly App[]; servers: readonly McpServer[]; p: Props }) {
  const connectedServers = servers.filter(server => server.connected);
  const hasAny = apps.length > 0 || connectedServers.length > 0;
  const busy = apps.some(app => p.refresh.get(appRefreshKey(app.slug))?.kind === "busy")
    || connectedServers.some(server => p.refresh.get(server.id)?.kind === "busy");
  return <div className="dsec dsplit dservers"><span>Connected</span>{hasAny && <button type="button" className="dbtn quiet small" disabled={busy} onClick={p.refreshAll}>{busy ? <Spinner /> : <Icon name="sync" size={12} />}Refresh all</button>}</div>;
}
function ComposioIntegrationRow({ p }: { p: Props }) {
  const [failedLogo, setFailedLogo] = useState(false);
  const info = p.composio;
  if (!info) return null;
  const subtitle = info.configured
    ? `Platform API key ••••${info.last4 ?? ""}`
    : "Add your Composio Platform API key to connect 500+ apps";

  return <>
    <div className="dappr" data-integration="composio">
      {!failedLogo
        ? <img className="dalogo" src="https://composio.dev/favicon.ico" alt="" onError={() => setFailedLogo(true)} />
        : <span className="dalogo"><Icon name="plug" size={16} /></span>}
      <span className="tt"><b>Composio</b><small>{subtitle}</small></span>
      {!p.composioOpen && (info.configured
        ? <><span className="dtag">Connected</span><button type="button" className="dbtn quiet small" onClick={p.openComposio}>Change key</button></>
        : <button type="button" className="dbtn pri" onClick={p.openComposio}>Configure</button>)}
    </div>
    {p.composioOpen && <form className="dform dmcp" onSubmit={e => { e.preventDefault(); p.saveComposioKey(); }}>
      <label className={`dfield${p.composioError ? " err" : ""}`}>
        <span>{p.composioError || "Composio Platform API key"}</span>
        <input id="composio-key" type="password" autoComplete="off" spellCheck={false} maxLength={512}
          placeholder="ak_..." defaultValue={p.composioKey} disabled={p.composioBusy} autoFocus
          onChange={e => p.changeComposioKey(e.currentTarget.value)}
          onKeyDown={e => { if (e.key === "Escape") p.cancelComposio(); }} />
        <small className="note">Get a Platform API key at platform.composio.dev. Stored encrypted on your server.</small>
      </label>
      <div className="dline">
        {p.composioBusy
          ? <span className="dmuted"><Spinner /> Verifying…</span>
          : <>
              <button type="submit" className="dbtn pri">Save key</button>
              {info.user_key && <button type="button" className="dbtn quiet warn" onClick={p.removeComposioKey}>Remove key</button>}
              <button type="button" className="dbtn quiet" onClick={p.cancelComposio}>Cancel</button>
            </>}
      </div>
    </form>}
  </>;
}
export function AppsListView(p: Props) {
  const connectedApps = (p.apps ?? []).filter(app => app.connected);
  const composioConfigured = p.composio ? p.composio.configured : true;
  const moreApps = (p.apps ?? []).filter(app => !app.connected && (app.kind !== "composio" || composioConfigured));
  const servers = p.servers ?? [];
  const connectedServers = servers.filter(server => server.connected), disconnectedServers = servers.filter(server => !server.connected);
  const hasConnected = connectedApps.length > 0 || servers.length > 0;
  const suggested = availableSuggestedApps(p.servers);
  const searching = p.appQuery.trim().length > 0;
  const shownMore = searching ? (p.searchResults ?? []) : moreApps;
  const hasMore = shownMore.length > 0 || suggested.length > 0 || p.servers !== null || !!p.composio?.configured;
  return <div className="dlist dapps" id="alist">{p.error ? <div className="derr dpad">{p.error}</div> : !p.apps && <div className="dmuted dpad"><Spinner /></div>}
    {(p.composio || p.rayfish || p.servers) && <div className="dsec dsplit dservers"><span>{p.composio || p.rayfish ? "Integrations" : ""}</span>{p.servers && !p.adding && <button type="button" className="dbtn quiet small" onClick={p.startAdd}><Icon name="add" size={12} />New connection</button>}</div>}
    {p.servers && p.adding && <AddServer p={p} />}
    <ComposioIntegrationRow p={p} />
    {p.rayfish && <RayfishRow state={p.rayfish} open={p.openRayfish} />}
    {hasConnected && <><ConnectedHeader apps={connectedApps} servers={servers} p={p} />{connectedApps.map(app => <AppRow key={app.slug} app={app} p={p} />)}{connectedServers.map(server => <ServerRow key={server.id} server={server} p={p} />)}{disconnectedServers.map(server => <ServerRow key={server.id} server={server} p={p} />)}</>}
    {hasMore && <>
      <div className="dsec">{hasConnected ? "More apps" : "Available"}</div>
      {p.composio?.configured && <div className="dpad"><label className="dfield"><input id="app-search" type="search" aria-label="Search apps" autoComplete="off" spellCheck={false} placeholder="Search apps (Gmail, Outlook, Slack, Linear, Notion…)" value={p.appQuery} onChange={e => p.changeAppQuery(e.currentTarget.value)} /></label></div>}
      {searching && p.searching && <div className="dmuted dpad"><Spinner /> Searching…</div>}
      {searching && p.searchError && <div className="derr dpad" role="alert">{p.searchError}</div>}
      {searching && !p.searching && !p.searchError && p.searchResults && p.searchResults.length === 0 && <div className="dmuted dpad">No apps found for &ldquo;{p.appQuery.trim()}&rdquo;.</div>}
      {shownMore.map(app => <AppRow key={app.slug} app={app} p={p} />)}
      {!searching && suggested.map(app => <SuggestedAppRow key={app.slug} app={app} p={p} />)}
      {p.composio && !p.composio.configured && <div className="dmuted dpad dblock">Configure Composio under Integrations above to connect Gmail, Calendar, Slack, Linear and 500+ apps.</div>}
      {p.servers && <div className="dmuted dpad dblock">Tools an app marks as read only run without asking; the rest ask first.</div>}
    </>}
    {p.mac && p.apps && <><div className="dsec">This Mac</div><div className="dappr on" data-open={p.mac.slug} role="button" tabIndex={0} onClick={() => p.openApp(MAC)} onKeyDown={e => openOnKey(e, () => p.openApp(MAC))}><span className="dalogo"><Icon name="laptop" size={16} /></span><span className="tt"><b>{p.mac.name}</b><small>{p.mac.description}</small></span><Chevron /></div></>}
  </div>;
}

export function AppBarFrame({ section, hints, children }: { section: "apps" | "mcp" | "appperms" | "rayfish"; hints: HintViewModel | null; children: ReactNode }) {
  return <>{section === "apps" && <div className="dhead"><span className="tt"><b>Apps</b><small>Connect once, then just ask from any chat</small></span></div>}{children}{hints && <HintView value={hints} />}</>;
}
