import { appLogo } from "../chat/approvals.ts";
import { Spinner } from "../ui/kit.tsx";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import type { ReactNode } from "react";
import { useLayoutEffect, useState, type KeyboardEvent, type RefObject } from "react";
import { Icon } from "../ui/icons.tsx";
import { plural } from "../ui/format.ts";
import { MAC } from "./app-permissions-view.tsx";
import { hostOf, type App, type AppAccount, type ConnectError, type McpRefresh, type McpServer } from "./apps.ts";

interface Props {
  apps: App[] | null; accounts: Record<string, AppAccount[]>; error: string; connecting: string | null; connectError: ConnectError | null;
  servers: McpServer[] | null; waiting: string | null; busy: string | null; adding: boolean; addError: string; serverName: string; serverUrl: string; serverToken: string; fields: { name: RefObject<HTMLInputElement | null>; url: RefObject<HTMLInputElement | null>; token: RefObject<HTMLInputElement | null> }; changeName(value: string): void; changeUrl(value: string): void; changeToken(value: string): void;
  /// Servers whose tools are being read again, or failed to be, by id.
  refresh: ReadonlyMap<string, McpRefresh>; refreshServer(id: string): void; refreshAll(): void;
  add(): void; startAdd(): void; cancelAdd(): void; cancelServer(): void; connectServer(id: string): void; removeServer(id: string): void; openServer(id: string): void;
  connectApp(slug: string): void; openApp(slug: string): void; cancelApp(): void;
  /// This Mac, when the app runs on one.
  mac: App | null;
}
function Logo({ app }: { app: App }) {
  const [failed, setFailed] = useState<string | null>(null), url = appLogo(app);
  return url && failed !== url ? <img className="dalogo" src={url} alt="" onError={() => setFailed(url)} /> : <span className="dalogo"><Icon name={app.slug === MAC ? "laptop" : "app"} size={16} /></span>;
}
/// The icon of a server's site, or a plug when it has none or it does not load.
export function ServerIcon({ server }: { server: McpServer }) {
  const [failed, setFailed] = useState<string | null>(null), url = server.icon_url ?? null;
  return url && failed !== url ? <img className="dalogo" src={url} alt="" onError={() => setFailed(url)} /> : <span className="dalogo"><Icon name="plug" size={16} /></span>;
}
function Chevron() { return <span className="dmuted"><Icon name="chev" /></span>; }
function Waiting({ cancel }: { cancel: () => void }) { return <><span className="dmuted"><Spinner /> Waiting for browser…</span><button className="dbtn quiet" onClick={e => { e.stopPropagation(); cancel(); }}>Cancel</button></>; }
function openOnKey(event: KeyboardEvent<HTMLElement>, action: () => void) { if (event.target === event.currentTarget && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); action(); } }
function AppRow({ app, p }: { app: App; p: Props }) {
  const accounts = p.accounts[app.slug], accountLine = accounts?.length ? accounts.map(a => a.address ?? `${app.name} account`).join(", ") : null;
  const open = () => p.openApp(app.slug), failed = p.connecting !== app.slug && p.connectError?.slug === app.slug ? p.connectError.message : null;
  return <div className={`dappr${app.connected ? " on" : ""}`} data-open={app.connected ? app.slug : undefined} role={app.connected ? "button" : undefined} tabIndex={app.connected ? 0 : undefined} onClick={app.connected ? open : undefined} onKeyDown={app.connected ? e => openOnKey(e, open) : undefined}>
    <Logo app={app} /><span className="tt"><b>{app.name}</b>{failed ? <small className="derr" role="alert">{failed}</small> : <small>{app.connected && accountLine || app.description}</small>}</span>
    {p.connecting === app.slug ? <Waiting cancel={p.cancelApp} /> : app.connected ? <><span className="dtag">Connected</span><Chevron /></> : !app.configured ? <span className="dmuted">Unavailable</span> : <button className="dbtn pri" disabled={!!p.connecting} onClick={() => p.connectApp(app.slug)}>Connect</button>}
  </div>;
}
function ServerRow({ server, p }: { server: McpServer; p: Props }) {
  const openable = server.connected && p.waiting !== server.id && p.busy !== server.id, open = () => p.openServer(server.id);
  const refresh = p.refresh.get(server.id) ?? null, failed = refresh?.kind === "failed" ? refresh.message : null;
  return <div className={`dappr${openable ? " on" : ""}`} data-mopen={openable ? server.id : undefined} role={openable ? "button" : undefined} tabIndex={openable ? 0 : undefined} onClick={openable ? open : undefined} onKeyDown={openable ? e => openOnKey(e, open) : undefined}>
    <ServerIcon server={server} /><span className="tt"><b>{server.name}</b>{failed ? <small className="derr" role="alert">{failed}</small> : <small>{hostOf(server.url)}</small>}</span>
    {p.waiting === server.id ? <Waiting cancel={p.cancelServer} /> : p.busy === server.id ? <span className="dmuted"><Spinner /></span> : server.connected ? <><span className="dtag ok">{plural(server.tools.length, "tool", "tools")}</span><RefreshButton server={server} refresh={refresh} run={p.refreshServer} /><Chevron /></> : <><span className="dtag ask">{server.sign_in ? "Sign-in expired" : "Not connected"}</span><button className="dbtn pri" disabled={!!p.busy} onClick={() => p.connectServer(server.id)}>{server.sign_in ? "Sign in" : "Retry"}</button><button className="dbtn quiet warn" disabled={!!p.busy} onClick={() => p.removeServer(server.id)}>Remove</button></>}
  </div>;
}
/// Reads a server's tools again; a spinner while it does.
export function RefreshButton({ server, refresh, run }: { server: McpServer; refresh: McpRefresh | null; run(id: string): void }) {
  const busy = refresh?.kind === "busy";
  return <button type="button" className="dbtn quiet small" aria-label="Refresh tools" title={`Read ${server.name}'s tools again`} aria-busy={busy} disabled={busy} onClick={e => { e.stopPropagation(); run(server.id); }} onKeyDown={e => e.stopPropagation()}>{busy ? <Spinner /> : <Icon name="sync" size={13} />}</button>;
}
function AddServer({ p }: { p: Props }) {
  const url = p.fields.url, busy = p.busy === "new";
  useLayoutEffect(() => { url.current?.focus(); }, []);
  return <form className="dform dmcp" onSubmit={e => { e.preventDefault(); p.add(); }}>
    <label className={`dfield${p.addError ? " err" : ""}`}><span>{p.addError || "Server URL"}</span><input ref={url} id="murl" className="url" maxLength={2000} placeholder="https://example.com/mcp" autoComplete="off" spellCheck={false} defaultValue={p.serverUrl} onChange={e => p.changeUrl(e.currentTarget.value)} disabled={busy} /></label>
    <label className="dfield"><span>Name</span><input ref={p.fields.name} id="mname" maxLength={60} placeholder="Team notes" autoComplete="off" spellCheck={false} defaultValue={p.serverName} onChange={e => p.changeName(e.currentTarget.value)} disabled={busy} /></label>
    <label className="dfield"><span>Token <small className="dmuted">Only if the server gives you one</small></span><input ref={p.fields.token} id="mtoken" type="password" maxLength={8192} placeholder="Optional" autoComplete="off" spellCheck={false} defaultValue={p.serverToken} onChange={e => p.changeToken(e.currentTarget.value)} disabled={busy} /></label>
    <div className="dline">{busy ? <span className="dmuted"><Spinner /> Connecting…</span> : <><button type="submit" className="dbtn pri">Add server<kbd><Icon name="ret" /></kbd></button><button type="button" className="dbtn quiet" onClick={p.cancelAdd}>Cancel</button></>}</div>
  </form>;
}
function ServersHeader({ servers, p }: { servers: McpServer[]; p: Props }) {
  const connected = servers.filter(server => server.connected), busy = connected.some(server => p.refresh.get(server.id)?.kind === "busy");
  return <div className="dsec dsplit dservers"><span>Your MCP servers</span>{connected.length > 0 && <button type="button" className="dbtn quiet small" disabled={busy} onClick={p.refreshAll}>{busy ? <Spinner /> : <Icon name="sync" size={12} />}Refresh all</button>}</div>;
}
export function AppsListView(p: Props) {
  const connected = (p.apps ?? []).filter(app => app.connected), more = (p.apps ?? []).filter(app => !app.connected);
  return <div className="dlist dapps" id="alist">{p.error ? <div className="derr dpad">{p.error}</div> : !p.apps && <div className="dmuted dpad"><Spinner /></div>}
    {!!connected.length && <><div className="dsec">Connected</div>{connected.map(app => <AppRow key={app.slug} app={app} p={p} />)}</>}
    {!!more.length && <><div className="dsec">{connected.length ? "More apps" : "Available"}</div>{more.map(app => <AppRow key={app.slug} app={app} p={p} />)}</>}
    {p.mac && p.apps && <><div className="dsec">This Mac</div><div className="dappr on" data-open={p.mac.slug} role="button" tabIndex={0} onClick={() => p.openApp(MAC)} onKeyDown={e => openOnKey(e, () => p.openApp(MAC))}><span className="dalogo"><Icon name="laptop" size={16} /></span><span className="tt"><b>{p.mac.name}</b><small>{p.mac.description}</small></span><Chevron /></div></>}
    {p.servers && <><ServersHeader servers={p.servers} p={p} />{p.servers.map(server => <ServerRow key={server.id} server={server} p={p} />)}{p.adding ? <AddServer p={p} /> : <div className="dpad"><button className="dbtn" onClick={p.startAdd}>Add MCP server</button></div>}<div className="dmuted dpad dblock">Tools a server marks as read only run without asking; the rest ask first.</div></>}
  </div>;
}

export function AppBarFrame({ section, hints, children }: { section: "apps" | "mcp" | "appperms"; hints: HintViewModel | null; children: ReactNode }) {
  return <>{section === "apps" && <div className="dhead"><span className="tt"><b>Apps</b><small>Connect once, then just ask from any chat</small></span></div>}{children}{hints && <HintView value={hints} />}</>;
}
