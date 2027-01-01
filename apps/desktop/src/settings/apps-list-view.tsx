import { appLogo } from "../chat/approvals.ts";
import { FormEnd, FormRow, IconAction, Segments, Spinner } from "../ui/kit.tsx";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import type { ReactNode } from "react";
import { useEffect, useLayoutEffect, useState, type KeyboardEvent } from "react";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import type { Secret } from "./secrets-state.ts";
import type { Device, DeviceList } from "./settings.ts";
import { plural } from "../ui/format.ts";
import { MAC } from "./app-permissions-view.tsx";
import { rayfishOffered, type RayfishState } from "./rayfish-state.ts";
import { RayfishRow } from "./rayfish-view.tsx";
import { tailscaleOffered, type TailscaleState } from "./tailscale-state.ts";
import { TailscaleRow } from "./tailscale-view.tsx";
import type { CloudflareState } from "./cloudflare-state.ts";
import { CloudflareRow } from "./cloudflare-view.tsx";
import type { AddFields, App, AppAccount, ComposioIntegration, ConnectError, KitesurfState, McpRefresh, McpServer, OnePasswordState, TelegramLogin } from "./apps.ts";
import { appRefreshKey } from "./apps.ts";
import { AUTH_CHOICES, addRow, chooseAuth, chooseScope, editRow, isLocalMcp, parseAuthChoice, removeRow, serverIcon, serverSubtitle, type AddDraft, type AuthDraft, type FormField, type PairRow, type ProxyDraft } from "./mcp-add-state.ts";

/// A mistake shown on the field it belongs to; `form` is one the server sent back.
/// A change to a form's draft, made to the draft as it is when the change lands, since inputs
/// keep their own text and the form is not drawn again for each key.
export type Edit<T> = (current: T) => T;

export type FormError = { field: FormField | "form"; message: string } | null;

interface Props {
  apps: App[] | null; accounts: Record<string, AppAccount[]>; error: string; connecting: string | null; connectError: ConnectError | null;
  servers: McpServer[] | null; waiting: string | null; busy: string | null; adding: boolean; addError: FormError; draft: AddDraft; fields: AddFields;
  /// Whether this app can store and run local desktop MCP servers.
  canLocal?: boolean;
  /// Takes the add form as typed; `redraw` when a choice or a row changed rather than text.
  changeDraft(edit: Edit<AddDraft>, redraw: boolean): void;
  /// Apps and servers whose tools are being read again, or failed to be, by key.
  refresh: ReadonlyMap<string, McpRefresh>; refreshApp(slug: string): void; refreshServer(id: string): void; refreshAll(): void;
  add(): void; startAdd(): void; cancelAdd(): void; cancelServer(): void; connectServer(id: string): void; removeServer(id: string): void; openServer(id: string): void;
  connectApp(slug: string): void; openApp(slug: string): void; cancelApp(): void;
  /// This Mac, when the app runs on one.
  mac: App | null;
  /// The user's Rayfish networks; null when the server is too old to have them.
  rayfish: RayfishState | null; openRayfish(): void;
  /// The user's tailnet; null likewise.
  tailscale: TailscaleState | null; openTailscale(): void;
  /// How the server is published; null when the server is too old to say.
  cloudflare: CloudflareState | null; openCloudflare(): void;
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
  /// 1Password Service Account integration.
  onepassword: OnePasswordState | null;
  onepasswordOpen: boolean;
  onepasswordToken: string;
  onepasswordBusy: boolean;
  onepasswordError: string;
  openOnePassword(): void;
  cancelOnePassword(): void;
  changeOnePasswordToken(value: string): void;
  saveOnePasswordToken(): void;
  removeOnePasswordToken(): void;
  refreshOnePassword(): void;
  /// Kitesurf CDP toggle for the assistant's browser on the server.
  kitesurf: KitesurfState | null;
  kitesurfBusy: boolean;
  kitesurfError: string;
  setKitesurf(enabled: boolean): void;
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
function ServerRow({ server, p }: { server: McpServer; p: Props }) {
  // A server that is not connected opens too, so its sign-in can be changed, for example to a token.
  const openable = p.waiting !== server.id && p.busy !== server.id, open = () => p.openServer(server.id);
  const refresh = p.refresh.get(server.id) ?? null, failed = refresh?.kind === "failed" ? refresh.message : null;
  const local = isLocalMcp(server.id);
  return <div className={`dappr${openable ? " on" : ""}`} data-mopen={openable ? server.id : undefined} role={openable ? "button" : undefined} tabIndex={openable ? 0 : undefined} onClick={openable ? open : undefined} onKeyDown={openable ? e => openOnKey(e, open) : undefined}>
    <ServerIcon server={server} /><span className="tt"><b>{server.name}</b>{failed ? <small className="derr" role="alert">{failed}</small> : <small className={server.transport?.kind === "stdio" ? "dmono" : undefined}>{serverSubtitle(server)}</small>}</span>
    {local && <span className="dtag">Local</span>}
    {p.waiting === server.id ? <Waiting cancel={p.cancelServer} /> : p.busy === server.id ? <span className="dmuted"><Spinner /></span> : server.connected ? <><span className="dtag ok">{plural(server.tools.length, "tool", "tools")}</span><RefreshButton name={server.name} refresh={refresh} run={() => p.refreshServer(server.id)} /><Chevron /></> : <><span className="dtag ask">{server.sign_in ? "Sign-in expired" : "Not connected"}</span><button className="dbtn pri" disabled={!!p.busy} onClick={e => { e.stopPropagation(); p.connectServer(server.id); }} onKeyDown={e => e.stopPropagation()}>{server.sign_in ? "Sign in" : "Retry"}</button><button className="dbtn quiet warn" disabled={!!p.busy} onClick={e => { e.stopPropagation(); p.removeServer(server.id); }} onKeyDown={e => e.stopPropagation()}>Remove</button><Chevron /></>}
  </div>;
}
/// Reads an app's or server's tools again; a spinner while it does.
export function RefreshButton({ name, refresh, run }: { name: string; refresh: McpRefresh | null; run(): void }) {
  const busy = refresh?.kind === "busy";
  return <button type="button" className="dbtn quiet small" aria-label="Refresh tools" title={`Read ${name}'s tools again`} aria-busy={busy} disabled={busy} onClick={e => { e.stopPropagation(); run(); }} onKeyDown={e => e.stopPropagation()}>{busy ? <Spinner /> : <Icon name="sync" size={13} />}</button>;
}
const VIA_CHOICES = [["http", "URL"], ["stdio", "Command"]] as const;
const SCOPE_CHOICES = [["remote", "Remote"], ["local", "Local"]] as const;
const PLACE_CHOICES = [["mac", "This Mac"], ["server", "Thingy server"]] as const;
const PROXY_CHOICES = [["none", "None"], ["rayfish", "Rayfish"], ["tailscale", "Tailscale"], ["custom", "Custom"]] as const;

/// What an HTTP server is reached through. Rayfish and Tailscale are offered on a server that has
/// them, and for a connection already on one. Typed text needs no redraw; another choice does.
export function ProxyChoice({ proxy, rayfish, openRayfish, tailscale, openTailscale, oauth, error, busy, change }: { proxy: ProxyDraft; rayfish: RayfishState | null; openRayfish(): void; tailscale: TailscaleState | null; openTailscale(): void; oauth: boolean; error: string; busy: boolean; change(proxy: ProxyDraft, redraw: boolean): void }) {
  const offered = PROXY_CHOICES.filter(([kind]) => kind === proxy.kind || (kind === "rayfish" ? rayfishOffered(rayfish) : kind !== "tailscale" || tailscaleOffered(tailscale)));
  const custom = proxy.kind === "custom";

  let note: ReactNode = null;
  if (oauth) note = "Unavailable with OAuth.";
  else if (proxy.kind === "rayfish") note = rayfish?.networks.length === 0
    ? <>You are on no network yet. <button type="button" className="dlink" onClick={openRayfish}>Join a network first</button></>
    : "Reaches a machine on your networks by name, such as http://nas.home.ray:8000/mcp.";
  else if (proxy.kind === "tailscale") note = tailscale?.status === "signed_out"
    ? <>You are not signed in to Tailscale. <button type="button" className="dlink" onClick={openTailscale}>Sign in first</button></>
    : "Reaches a machine on your tailnet by name, such as http://nas:8000/mcp.";

  return <>
    <FormRow title="Proxy" id={null} error={custom ? "" : error} note={note}>
      <Segments title="Proxy" options={offered} value={proxy.kind} disabled={kind => busy || oauth && kind !== "none"} pick={kind => change(kind === "custom" ? { kind, url: "" } : { kind }, true)} />
    </FormRow>
    {custom && <FormRow title="Proxy URL" id="mproxy" error={error} note="HTTP, HTTPS or SOCKS5h.">
      <input id="mproxy" className="url" type="text" inputMode="url" autoComplete="off" spellCheck={false} maxLength={8192}
        placeholder="https://proxy.example.com" defaultValue={proxy.url} disabled={busy}
        onChange={event => change({ kind: "custom", url: event.currentTarget.value }, false)} />
    </FormRow>}
  </>;
}

function AddServer({ p }: { p: Props }) {
  const draft = p.draft, busy = p.busy === "new", error = p.addError, change = p.changeDraft;
  const http = draft.via === "http", first = http ? p.fields.url : p.fields.line;
  const canLocal = !!p.canLocal, local = canLocal && draft.scope === "local";
  const said = (field: FormField | "form") => error?.field === field ? error.message : "";
  const text = { autoComplete: "off", spellCheck: false, disabled: busy } as const;
  useLayoutEffect(() => { first.current?.focus(); }, [draft.via]);

  return <form className="dfrows new" onSubmit={e => { e.preventDefault(); p.add(); }}>
    <FormRow title="Connect with" id={null} error="" note={null}>
      <Segments title="Connect with" options={VIA_CHOICES} value={draft.via} disabled={() => busy} pick={via => change(d => ({ ...d, via }), true)} />
    </FormRow>
    {canLocal && <FormRow title="Location" id={null} error="" note={local ? "Stays on this computer. Available while Thingy is open here." : null}>
      <Segments title="Location" options={SCOPE_CHOICES} value={draft.scope} disabled={() => busy} pick={scope => change(d => chooseScope(d, scope), true)} />
    </FormRow>}
    {http
      ? <FormRow key="url" title="Server URL" id="murl" error={said("url")} note={null}><input ref={p.fields.url} id="murl" className="url" maxLength={2000} placeholder={local ? "http://127.0.0.1:8080/mcp" : "https://example.com/mcp"} {...text} defaultValue={draft.url} onChange={e => { const url = e.currentTarget.value; change(d => ({ ...d, url }), false); }} /></FormRow>
      : <FormRow key="line" title="Command" id="mline" error={said("line")} note={null}><input ref={p.fields.line} id="mline" className="url" maxLength={8000} placeholder="npx -y @modelcontextprotocol/server-filesystem ~/Documents" {...text} defaultValue={draft.line} onChange={e => { const line = e.currentTarget.value; change(d => ({ ...d, line }), false); }} /></FormRow>}
    <FormRow title="Name" id="mname" error={said("name")} note={null}><input ref={p.fields.name} id="mname" maxLength={60} placeholder="Team notes" {...text} defaultValue={draft.name} onChange={e => { const name = e.currentTarget.value; change(d => ({ ...d, name, nameTyped: true }), false); }} /></FormRow>
    {http
      ? <>
        <AuthFields auth={draft.auth} error={error} busy={busy} prefix="m" guesses change={(edit, redraw) => change(d => ({ ...d, auth: edit(d.auth) }), redraw)} />
        <ProxyChoice proxy={draft.proxy} rayfish={local ? null : p.rayfish} openRayfish={p.openRayfish} tailscale={local ? null : p.tailscale} openTailscale={p.openTailscale} oauth={draft.auth.choice === "oauth"} error={said("proxy")} busy={busy} change={(proxy, redraw) => change(d => ({ ...d, proxy }), redraw)} />
      </>
      : <>
        <PairRows rows={draft.env} title="Environment" what="Variable" placeholder="API_KEY" prefix="menv" error={said("env")} busy={busy} change={(edit, redraw) => change(d => ({ ...d, env: edit(d.env) }), redraw)} />
        {!local && <>
          <SecretPicks picked={draft.secrets} busy={busy} change={secrets => change(d => ({ ...d, secrets }), true)} />
          <RunsOn draft={draft} busy={busy} change={change} />
        </>}
      </>}
    <FormEnd submit="Add server" busy={busy ? "Connecting…" : null} ready={true} error={said("form")} cancel={p.cancelAdd} />
  </form>;
}

/// Where a command server runs: this Mac, another of the user's computers, or the Thingy server.
function RunsOn({ draft, busy, change }: { draft: AddDraft; busy: boolean; change: Props["changeDraft"] }) {
  const others = useComputers().filter(computer => !computer.this_device);
  const note = draft.place === "mac" ? `Works only while ${draft.computer === null ? "this Mac" : "that computer"} is linked to Thingy.` : null;
  if (others.length === 0) {
    return <FormRow title="Runs on" id={null} error="" note={note}>
      <Segments title="Runs on" options={PLACE_CHOICES} value={draft.place} disabled={() => busy} pick={place => change(d => ({ ...d, place }), true)} />
    </FormRow>;
  }

  const pick = (value: string) => change(d => value === "mac" || value === "server" ? { ...d, place: value, computer: null } : { ...d, place: "mac", computer: value }, true);
  return <FormRow title="Runs on" id="mplace" error="" note={note}>
    <span className="dfrow-pick"><select id="mplace" value={draft.computer ?? draft.place} disabled={busy} onChange={e => pick(e.currentTarget.value)}>
      <option value="mac">This Mac</option>
      {others.map(computer => <option key={computer.id} value={computer.id}>{computer.name}</option>)}
      <option value="server">Thingy server</option>
    </select><Icon name="caretDown" size={14} /></span>
  </FormRow>;
}

/// The user's computers, once the server listed them.
export function useComputers(): Device[] {
  const [computers, setComputers] = useState<Device[]>([]);
  useEffect(() => {
    invoke<DeviceList | null>("list_devices").then(list => setComputers((list?.devices ?? []).filter(device => device.kind === "desktop")), () => setComputers([]));
  }, []);
  return computers;
}

/// The saved secrets a command server may get; nothing when there are none.
function SecretPicks({ picked, busy, change }: { picked: string[]; busy: boolean; change(picked: string[]): void }) {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => {
    invoke<Secret[] | null>("list_secrets").then(list => setNames((list ?? []).filter(secret => !secret.unreadable).map(secret => secret.name)), () => setNames([]));
  }, []);
  if (names.length === 0) return null;

  return <FormRow title="Secrets" id={null} error="" note={picked.length ? "The server gets the real values, as variables of the same names." : null}>
    <div className="dfrow-pairs" role="group" aria-label="Secrets">
      {names.map(name => <label key={name}><input type="checkbox" checked={picked.includes(name)} disabled={busy} onChange={e => change(e.currentTarget.checked ? [...picked, name] : picked.filter(other => other !== name))} /> <span className="dmono">{name}</span></label>)}
    </div>
  </FormRow>;
}

/// How an HTTP server signs in: the method, then the fields it needs. Secrets are password
/// inputs. Shared by the add form, where Thingy `guesses` the method unless one is picked, and a
/// server's Change sign-in.
export function AuthFields({ auth, error, busy, prefix, guesses = false, change }: { auth: AuthDraft; error: FormError; busy: boolean; prefix: string; guesses?: boolean; change(edit: Edit<AuthDraft>, redraw: boolean): void }) {
  const said = (field: FormField) => error?.field === field ? error.message : "";
  const secret = { type: "password", autoComplete: "off", spellCheck: false, maxLength: 8192, disabled: busy } as const;

  return <>
    <FormRow title="Sign-in" id={`${prefix}auth`} error="" note={auth.choice === "oauth" ? "Thingy opens the server's sign-in in your browser." : guesses && auth.choice === "none" ? "Thingy finds out how the server signs in." : null}>
      <span className="dfrow-pick"><select id={`${prefix}auth`} value={auth.choice} disabled={busy} onChange={e => { const choice = parseAuthChoice(e.currentTarget.value); change(a => chooseAuth(a, choice), true); }}>{AUTH_CHOICES.map(item => <option key={item.choice} value={item.choice}>{guesses && item.choice === "none" ? "Automatic" : item.label}</option>)}</select><Icon name="caretDown" size={14} /></span>
    </FormRow>
    {auth.choice === "bearer" && <FormRow title="Token" id={`${prefix}token`} error={said("token")} note={null}><input id={`${prefix}token`} {...secret} placeholder="Paste the token" defaultValue={auth.token} onChange={e => { const token = e.currentTarget.value; change(a => ({ ...a, token }), false); }} /></FormRow>}
    {auth.choice === "headers" && <PairRows rows={auth.headers} title="Headers" what="Header" placeholder="X-API-Key" prefix={`${prefix}hdr`} error={said("headers")} busy={busy} change={(edit, redraw) => change(a => ({ ...a, headers: edit(a.headers) }), redraw)} />}
    {auth.choice === "basic" && <>
      <FormRow title="User" id={`${prefix}user`} error={said("user")} note={null}><input id={`${prefix}user`} maxLength={500} autoComplete="off" spellCheck={false} disabled={busy} defaultValue={auth.user} onChange={e => { const user = e.currentTarget.value; change(a => ({ ...a, user }), false); }} /></FormRow>
      <FormRow title="Password" id={`${prefix}password`} error="" note={null}><input id={`${prefix}password`} {...secret} defaultValue={auth.password} onChange={e => { const password = e.currentTarget.value; change(a => ({ ...a, password }), false); }} /></FormRow>
    </>}
  </>;
}

/// Name and value rows, such as headers or environment variables, each with Remove.
function PairRows({ rows, title, what, placeholder, prefix, error, busy, change }: { rows: PairRow[]; title: string; what: string; placeholder: string; prefix: string; error: string; busy: boolean; change(edit: Edit<PairRow[]>, redraw: boolean): void }) {
  const each = what.toLowerCase();

  return <FormRow title={title} id={null} error={error} note={null}>
    <div className="dfrow-pairs" role="group" aria-label={title}>
      {rows.map((row, index) => <div className="dpair" key={row.id}>
        <input id={`${prefix}${row.id}n`} aria-label={`${what} ${index + 1} name`} className="url" maxLength={200} placeholder={placeholder} autoComplete="off" spellCheck={false} disabled={busy} defaultValue={row.name} onChange={e => { const text = e.currentTarget.value; change(current => editRow(current, row.id, "name", text), false); }} />
        <input id={`${prefix}${row.id}v`} aria-label={`${what} ${index + 1} value`} type="password" maxLength={8192} placeholder="Value" autoComplete="off" spellCheck={false} disabled={busy} defaultValue={row.value} onChange={e => { const text = e.currentTarget.value; change(current => editRow(current, row.id, "value", text), false); }} />
        <IconAction icon="x" label={`Remove ${each} ${index + 1}`} disabled={busy} run={() => change(current => removeRow(current, row.id), true)} />
      </div>)}
      <IconAction icon="plus" label={`Add ${each}`} disabled={busy} run={() => change(addRow, true)} />
    </div>
  </FormRow>;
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
function OnePasswordIntegrationRow({ p }: { p: Props }) {
  const info = p.onepassword;
  if (!info) return null;
  const vaultNames = info.vaults.map(v => v.name).join(", ");
  const subtitle = info.unavailable
    ? info.unavailable
    : info.connected
      ? [
          vaultNames || "Connected",
          plural(info.secret_count, "secret", "secrets"),
          info.last4 ? `••••${info.last4}` : null,
        ].filter(Boolean).join(" · ")
      : "Load secrets from a 1Password vault into the secrets proxy";

  return <>
    <div className={`dappr${info.connected ? " on" : ""}`} data-integration="onepassword">
      <img className="dalogo" src="1password.svg" alt="" />
      <span className="tt"><b>1Password</b>{info.error ? <small className="derr" role="alert">{info.error}</small> : <small>{subtitle}</small>}</span>
      {info.unavailable ? <span className="dmuted">Unavailable</span> : !p.onepasswordOpen && (info.connected
        ? <>
            <span className="dtag ok">Connected</span>
            <button type="button" className="dbtn quiet small" aria-label="Refresh 1Password" title="Reload secrets from 1Password" disabled={p.onepasswordBusy} onClick={p.refreshOnePassword}>{p.onepasswordBusy ? <Spinner /> : <Icon name="sync" size={13} />}</button>
            <button type="button" className="dbtn quiet small" onClick={p.openOnePassword}>Manage</button>
          </>
        : <button type="button" className="dbtn pri" onClick={p.openOnePassword}>Connect</button>)}
    </div>
    {p.onepasswordOpen && <form className="dform dmcp" onSubmit={e => { e.preventDefault(); p.saveOnePasswordToken(); }}>
      {info.connected && <div className="dblock" role="region" aria-label="1Password permissions">
        {info.warnings.map(warning => <div key={warning} className="derr" role="alert">{warning}</div>)}
        <small className="note">Read-only access via `op`. Vaults: {vaultNames || "none"}. Commands still ask for approval before using any secret and never see raw values.</small>
        {info.secrets.length > 0 && <div className="dmuted" style={{ marginTop: 6 }}>
          {info.secrets.map(secret => <div key={secret.name}><span className="dmono">{secret.name}</span> to <span className="dmono">{secret.hosts.join(", ")}</span></div>)}
        </div>}
      </div>}
      <label className={`dfield${p.onepasswordError ? " err" : ""}`}>
        <span>{p.onepasswordError || "1Password Service Account token"}</span>
        <input id="onepassword-token" type="password" autoComplete="off" spellCheck={false} maxLength={2048}
          placeholder="ops_..." defaultValue={p.onepasswordToken} disabled={p.onepasswordBusy} autoFocus={!info.connected}
          onChange={e => p.changeOnePasswordToken(e.currentTarget.value)}
          onKeyDown={e => { if (e.key === "Escape") p.cancelOnePassword(); }} />
        <small className="note">Create a read-only Service Account scoped to one dedicated vault (never Personal or Private). Item website URLs become allowed hosts; commands still ask before use.</small>
      </label>
      <div className="dline">
        {p.onepasswordBusy
          ? <span className="dmuted"><Spinner /> Verifying…</span>
          : <>
              <button type="submit" className="dbtn pri">{info.connected ? "Update token" : "Connect"}</button>
              {info.connected && <button type="button" className="dbtn quiet warn" onClick={p.removeOnePasswordToken}>Disconnect</button>}
              <button type="button" className="dbtn quiet" onClick={p.cancelOnePassword}>{info.connected ? "Done" : "Cancel"}</button>
            </>}
      </div>
    </form>}
  </>;
}
function KitesurfIntegrationRow({ p }: { p: Props }) {
  const info = p.kitesurf;
  if (!info || !info.can_change) return null;
  const subtitle = info.unavailable
    ? info.unavailable
    : info.enabled
      ? "Assistant browser connects over CDP to wss://kitesurf.dev/devtools/browser (stateless, logins do not stay)"
      : "Run the assistant browser over CDP on wss://kitesurf.dev/devtools/browser instead of local Chrome";

  return <div className="dappr" data-integration="kitesurf">
    <img className="dalogo" src="kitesurf.svg" alt="" />
    <span className="tt"><b>Kitesurf</b>{p.kitesurfError ? <small className="derr" role="alert">{p.kitesurfError}</small> : <small>{subtitle}</small>}</span>
    {info.unavailable
      ? <span className="dmuted">Unavailable</span>
      : <button type="button" className="dswitch" role="switch" id="kitesurfCdp" aria-label="Use Kitesurf CDP" aria-checked={info.enabled} disabled={p.kitesurfBusy} onClick={() => p.setKitesurf(!info.enabled)} />}
  </div>;
}
export function AppsListView(p: Props) {
  const connectedApps = (p.apps ?? []).filter(app => app.connected);
  const composioConfigured = p.composio ? p.composio.configured : true;
  const moreApps = (p.apps ?? []).filter(app => !app.connected && (app.kind !== "composio" || composioConfigured));
  const servers = p.servers ?? [];
  const connectedServers = servers.filter(server => server.connected), disconnectedServers = servers.filter(server => !server.connected);
  const hasConnected = connectedApps.length > 0 || servers.length > 0;
  const searching = p.appQuery.trim().length > 0;
  const shownMore = searching ? (p.searchResults ?? []) : moreApps;
  const hasMore = shownMore.length > 0 || p.servers !== null || !!p.composio?.configured;
  const hasIntegrations = !!(p.composio || p.onepassword || p.rayfish || p.tailscale || p.kitesurf?.can_change);
  return <div className="dlist dapps" id="alist">{p.error ? <div className="derr dpad">{p.error}</div> : !p.apps && <div className="dmuted dpad"><Spinner /></div>}
    {(hasIntegrations || p.servers) && <div className="dsec dsplit dservers"><span>{hasIntegrations ? "Integrations" : ""}</span>{p.servers && !p.adding && <button type="button" className="dbtn quiet small" onClick={p.startAdd}><Icon name="add" size={12} />New connection</button>}</div>}
    {p.servers && p.adding && <AddServer p={p} />}
    <ComposioIntegrationRow p={p} />
    <OnePasswordIntegrationRow p={p} />
    <KitesurfIntegrationRow p={p} />
    {p.rayfish && <RayfishRow state={p.rayfish} open={p.openRayfish} />}
    {p.tailscale && <TailscaleRow state={p.tailscale} open={p.openTailscale} />}
    <CloudflareRow state={p.cloudflare} open={p.openCloudflare} />
    {hasConnected && <><ConnectedHeader apps={connectedApps} servers={servers} p={p} />{connectedApps.map(app => <AppRow key={app.slug} app={app} p={p} />)}{connectedServers.map(server => <ServerRow key={server.id} server={server} p={p} />)}{disconnectedServers.map(server => <ServerRow key={server.id} server={server} p={p} />)}</>}
    {(p.apps || p.error) && hasMore && <>
      <div className="dsec">{hasConnected ? "More apps" : "Available"}</div>
      {p.composio?.configured && <div className="dpad"><label className="dfield"><input id="app-search" type="search" aria-label="Search apps" autoComplete="off" spellCheck={false} placeholder="Search apps (Gmail, Outlook, Slack, Linear, Notion…)" value={p.appQuery} onChange={e => p.changeAppQuery(e.currentTarget.value)} /></label></div>}
      {searching && p.searching && <div className="dmuted dpad"><Spinner /> Searching…</div>}
      {searching && p.searchError && <div className="derr dpad" role="alert">{p.searchError}</div>}
      {searching && !p.searching && !p.searchError && p.searchResults && p.searchResults.length === 0 && <div className="dmuted dpad">No apps found for &ldquo;{p.appQuery.trim()}&rdquo;.</div>}
      {shownMore.map(app => <AppRow key={app.slug} app={app} p={p} />)}
      {p.composio && !p.composio.configured && <div className="dmuted dpad dblock">Configure Composio under Integrations above to connect Gmail, Calendar, Slack, Linear and 500+ apps.</div>}
      {p.servers && <div className="dmuted dpad dblock">Tools an app marks as read only run without asking; the rest ask first.</div>}
    </>}
    {p.mac && p.apps && <><div className="dsec">This Mac</div><div className="dappr on" data-open={p.mac.slug} role="button" tabIndex={0} onClick={() => p.openApp(MAC)} onKeyDown={e => openOnKey(e, () => p.openApp(MAC))}><span className="dalogo"><Icon name="laptop" size={16} /></span><span className="tt"><b>{p.mac.name}</b><small>{p.mac.description}</small></span><Chevron /></div></>}
  </div>;
}

export function AppBarFrame({ section, hints, children }: { section: "apps" | "mcp" | "appperms" | "rayfish" | "tailscale" | "cloudflare"; hints: HintViewModel | null; children: ReactNode }) {
  return <>{section === "apps" && <div className="dhead"><span className="tt"><b>Apps</b><small>Connect once, then just ask from any chat</small></span></div>}{children}{hints && <HintView value={hints} />}</>;
}
