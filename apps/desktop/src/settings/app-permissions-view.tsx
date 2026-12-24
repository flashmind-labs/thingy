import { useTickScroll } from "../ui/tick-scroll.ts";
import { Spinner } from "../ui/kit.tsx";
import { Icon } from "../ui/icons.tsx";
import { appLogo } from "../chat/approvals.ts";
import { useRef, useState, type ReactNode } from "react";
import type { App, AppAccount, Level, TelegramLogin } from "./apps.ts";
import { TelegramLoginForm, type Edit } from "./apps-list-view.tsx";
import { SEARCH_ABOVE, findTools, groupTools, stateOf, type AppTool, type AppTools, type ToolState } from "./tool-permissions-state.ts";

/// What each tool page does with one tool: set it, and confirm or cancel letting one that sends or deletes run.
export interface ToolActions {
  confirming: string | null; saving: boolean;
  choose(tool: string, state: "allow" | "ask"): void; confirm(): void; cancel(): void;
}
interface Props extends ToolActions {
  /// Returns to the list of apps; null in Settings, whose breadcrumb does it.
  back: (() => void) | null;
  app: App; tools: AppTools | null; error: string; accountsError: string; accounts: AppAccount[] | null;
  connecting: boolean; busy: string | null; removing: string | null;
  retry(): void; addAccount(): void; cancelSignIn(): void; confirmAccount(id: string): void; cancelAccount(): void; removeAccount(id: string): void; disconnect(): void; setLevel(level: Level): void;
  telegramLogin?: TelegramLogin | null;
  changeTelegramLogin?: (edit: Edit<TelegramLogin>) => void;
  submitTelegramLogin?: () => void;
  cancelTelegramLogin?: () => void;
}
/// The Mac's slug, which has no accounts to disconnect.
export const MAC = "mac";
const levels: [Level, string, string][] = [["ask", "Ask first", "Thingy shows what it is about to do and waits for you."], ["allow", "Always allow", "Thingy sends, changes and deletes without asking."], ["read", "Read only", "Thingy can search and read, never change anything."]];
const macLevels: [Level, string, string][] = [["allow", "Allow", "Thingy clicks, types and opens apps without asking."], ["ask", "Ask first", "Thingy asks once a request before it acts, except for the actions you allow."], ["read", "Off", "Thingy can look at the screen, never click or type."]];
const NOTES: Record<AppTool["kind"], string> = { reads: "", acts: "", destroys: "Sends to other people or deletes", mac: "" };

/// The arrow in a page's header that returns to the list of apps.
export function BackToApps({ back }: { back: (() => void) | null }) {
  return back && <button type="button" className="dhead-back" aria-label="Back to Apps" title="Back to Apps" onClick={back}><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M15 6l-6 6 6 6" /></svg></button>;
}

/// One tool and its Allow or Ask control; letting a tool that sends or deletes run asks to confirm first.
export function ToolRow({ tools, tool, label, p, extra }: { tools: AppTools; tool: AppTool; label: string; p: ToolActions; extra: ReactNode }) {
  const state: ToolState = stateOf(tools, tool), note = NOTES[tool.kind];
  if (p.confirming === tool.tool) return <div className="daction dtool" data-tool={tool.tool}><span>{label}<small className="derr">Runs without asking, even when it sends or deletes</small></span><button className="dbtn quiet" onClick={p.cancel}>Cancel</button><button className="dbtn warn" disabled={p.saving} onClick={p.confirm}>Allow</button>{extra}</div>;
  return <div className="daction dtool" data-tool={tool.tool}><span>{label}{note && <small>{note}</small>}</span>
    {tool.kind === "reads" ? <span className="dtag ok">Allowed</span> : state === "off" ? <span className="dtag">Off</span>
      : <div className="dchips" role="radiogroup" aria-label={label}>{(["allow", "ask"] as const).map(choice => <button key={choice} type="button" className="dchip" role="radio" aria-checked={state === choice} aria-pressed={state === choice} data-choice={choice} disabled={p.saving} onClick={() => p.choose(tool.tool, choice)}>{choice === "allow" ? "Allow" : "Ask"}</button>)}</div>}
    {extra}</div>;
}

export function ToolList({ children }: { children: ReactNode }) {
  const list = useRef<HTMLDivElement>(null);
  useTickScroll(list, ".dsec, .daction", true);

  return <div ref={list} className="dtool-list" role="region" aria-label="Tools" tabIndex={0}>{children}</div>;
}

/// An app's tools: how many it has, a search over them, and the groups by what they do.
function AppToolList({ tools, p }: { tools: AppTools; p: ToolActions }) {
  const [query, setQuery] = useState(""), found = findTools(tools, query);

  return <><div className="dsec dsplit"><span>Tools</span><span>{query.trim() ? `${found.tools.length} of ${tools.tools.length}` : tools.tools.length}</span></div>
    {tools.tools.length > SEARCH_ABOVE && <div className="dpad"><label className="dfield"><input type="search" aria-label="Search tools" placeholder="Search tools" autoComplete="off" spellCheck={false} value={query} onChange={event => setQuery(event.currentTarget.value)} /></label></div>}
    {found.tools.length ? <ToolList><ToolGroups tools={found} p={p} /></ToolList> : <div className="dmuted dpad">No tools match</div>}</>;
}

/// The tools in groups by what they do.
function ToolGroups({ tools, p }: { tools: AppTools; p: ToolActions }) {
  return <>{groupTools(tools).map(group => <div key={group.kind}><div className="dsec">{group.title}</div>{group.tools.map(tool => <ToolRow key={tool.tool} tools={tools} tool={tool} label={tool.label} p={p} extra={null} />)}</div>)}</>;
}
function Logo({ app }: { app: App }) {
  const [failed, setFailed] = useState<string | null>(null), url = appLogo(app);
  return url && failed !== url ? <img className="dalogo" src={url} alt="" onError={() => setFailed(url)} /> : <span className="dalogo"><Icon name={app.slug === MAC ? "laptop" : "app"} size={16} /></span>;
}
export function AppPermissionsView(p: Props) {
  const { app, tools, accounts } = p, mac = app.slug === MAC;
  return <><div className="dhead"><BackToApps back={p.back} /><Logo key={app.slug} app={app} /><span className="tt"><b>{app.name}</b><small>What Thingy may do here</small></span></div><div className="dlist dapps" id="plist">
    {p.error ? <div className="derr dpad">{p.error}</div> : !tools && <div className="dmuted dpad"><Spinner /></div>}
    {p.accountsError && <><div className="dsec">Accounts</div><div className="daction"><span className="derr">{app.name} accounts did not load: {p.accountsError}</span></div></>}
    {(p.error || p.accountsError) && <div className="dpad"><button className="dbtn" onClick={p.retry}>Retry</button></div>}
    {!!accounts?.length && <><div className="dsec">Accounts</div>{accounts.map((account, index) => <div className="daction" key={account.id}><span>{account.address ?? `${app.name} account`}{index === 0 && accounts.length > 1 && <> <small className="dmuted dinline">Default</small></>}</span>{p.busy === `account:${account.id}` ? <span className="dmuted"><Spinner /></span> : p.removing === account.id ? <><span className="dmuted">{accounts.length === 1 ? `Disconnects ${app.name}` : "Thingy stops using this account"}</span><button className="dbtn quiet" onClick={p.cancelAccount}>Cancel</button><button className="dbtn warn" onClick={() => p.removeAccount(account.id)}>Remove</button></> : <button className="dbtn quiet warn" onClick={() => p.confirmAccount(account.id)}>Remove</button>}</div>)}
      {p.telegramLogin && p.changeTelegramLogin && p.submitTelegramLogin && p.cancelTelegramLogin
        ? <TelegramLoginForm login={p.telegramLogin} change={p.changeTelegramLogin} submit={p.submitTelegramLogin} cancel={p.cancelTelegramLogin} />
        : p.connecting ? <div className="dpad dline"><span className="dmuted"><Spinner /> Waiting for browser…</span><button className="dbtn quiet" onClick={p.cancelSignIn}>Cancel</button></div> : <div className="dpad"><button className="dbtn" onClick={p.addAccount}>Add another account</button></div>}
      <div className="dmuted dpad dblock">{app.kind === "telegram" ? "Thingy uses the first account unless you name another. Each Telegram account keeps its own session on your server." : `Thingy uses the first account unless you name another, like "check my work inbox". To add a different account, sign out of ${app.name} in the browser first.`}</div></>}
    {tools && <><div className="dsec">When Thingy acts {mac ? "on this Mac" : `in ${app.name}`}</div>{(mac ? macLevels : levels).map(([level, title, detail]) => <button className="dlevel" role="radio" aria-checked={tools.level === level} disabled={p.saving} key={level} onClick={() => p.setLevel(level)}><span className="dradio" /><span className="tt"><b>{title}</b><small>{detail}</small></span></button>)}
      <AppToolList key={app.slug} tools={tools} p={p} />
      <div className="dmuted dpad dblock">{mac ? "Before Thingy sends, pays, deletes or enters a password on this Mac, it asks you in the chat." : "Tools that only read run without asking. Choose Allow to let one run without asking, or Always allow this tool on its card in the chat."}</div></>}
    {!mac && <div className="dpad"><button className="dbtn warn" id="disconnect" disabled={p.saving} onClick={p.disconnect}>Disconnect {app.name}{(accounts?.length ?? 0) > 1 ? " (all accounts)" : ""}</button></div>}
  </div></>;
}
