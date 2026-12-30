import { useState, type ReactNode } from "react";
import { Icon } from "../ui/icons.tsx";
import { FormEnd, FormRow, IconAction, Spinner } from "../ui/kit.tsx";
import { AuthFields, ProxyChoice, RefreshButton, ServerIcon, useComputers, type Edit, type FormError } from "./apps-list-view.tsx";
import { MAX_SERVER_NAME, authSummary, isLocalMcp, joinCommandLine, placeLabel, processLine, proxyDraftOf, type AuthDraft, type ProxyDraft } from "./mcp-add-state.ts";
import type { RayfishState } from "./rayfish-state.ts";
import type { TailscaleState } from "./tailscale-state.ts";
import type { McpComputer, McpRefresh, McpServer, McpTools } from "./apps.ts";
import { BackToApps, ToolList, ToolRow, type ToolActions } from "./app-permissions-view.tsx";
import { groupTools, type AppTools } from "./tool-permissions-state.ts";

interface Props {
  /// Returns to the list of apps; null in Settings, whose breadcrumb does it.
  back: (() => void) | null;
  server: McpServer; tools: McpTools | null; perms: AppTools | null; error: string; confirming: boolean; busy: boolean; actions: ToolActions;
  /// The server's tools being read again, or why that failed.
  refresh: McpRefresh | null; refreshTools(): void;
  toggle(name: string): void; confirmRemove(): void; cancelRemove(): void; remove(): void;
  /// Whether its browser sign-in is open; the Change sign-in fields while open, and why the change failed.
  waiting: boolean; authEdit: AuthDraft | null; authError: FormError;
  rayfish: RayfishState | null; openRayfish(): void;
  tailscale: TailscaleState | null; openTailscale(): void;
  saveProxy(proxy: ProxyDraft): Promise<boolean>;
  saveComputer(id: string): Promise<boolean>;
  startAuth(): void; changeAuth(edit: Edit<AuthDraft>, redraw: boolean): void; cancelAuth(): void; saveAuth(): void;
  /// The Rename field while open, and why the rename failed.
  nameEdit: string | null; nameError: string | null;
  startRename(): void; changeName(name: string): void; cancelRename(): void; saveName(): void;
}
type ListedTool = McpTools["tools"][number];
const label = (name: string) => name.replace(/[_-]/g, " ").trim().replace(/^./, c => c.toUpperCase());
export function McpView(p: Props) {
  const tools = p.tools, count = tools?.tools.filter(tool => tool.enabled).length ?? 0;
  return <><div className="dhead">{p.back && <><BackToApps back={p.back} /><ServerIcon server={p.server} /></>}<span className="tt">{p.back && <b>{p.server.name}</b>}{p.refresh?.kind === "failed" ? <small className="derr" role="alert">{p.refresh.message}</small> : <small className="dmono">{p.server.url}</small>}</span><RefreshButton name={p.server.name} refresh={p.refresh} run={p.refreshTools} /></div><div className="dlist dapps" id="tlist">
    <Name p={p} />
    <Connection p={p} />
    {p.server.transport?.kind === "http" && <ProxySettings key={p.server.id} p={p} />}
    {p.error ? <div className="derr dpad">{p.error}</div> : !tools && <div className="dmuted dpad"><Spinner /></div>}
    {tools && <><div className="dsec dsplit"><span>Tools</span><span>{count} of {tools.tools.length} on</span></div>
      <ToolList>
        {p.perms ? <Grouped tools={tools} perms={p.perms} p={p} /> : tools.tools.map(tool => <Row key={tool.name} tool={tool} p={p} />)}
      </ToolList>
      <div className="dmuted dpad dblock">Tools the server marks as read only run without asking; the rest ask first unless you allow them.</div></>}
    <div className="dpad dline">{p.confirming ? <><span className="dmuted">Thingy stops using this server</span><button className="dbtn quiet" disabled={p.busy} onClick={p.cancelRemove}>Cancel</button><button className="dbtn warn" disabled={p.busy} onClick={p.remove}>Remove</button></> : <button className="dbtn warn" disabled={p.busy} onClick={p.confirmRemove}>Remove server</button>}</div>
  </div></>;
}

/// The name Thingy shows for the server, which the user can change. Its tools keep their names.
function Name({ p }: { p: Props }) {
  const edit = p.nameEdit;
  if (edit === null) {
    return <Setting title="Name" value={p.server.name}>
      <IconAction icon="edit" label="Rename" disabled={p.busy} run={p.startRename} />
    </Setting>;
  }

  return <form className="dfrows" onSubmit={e => { e.preventDefault(); p.saveName(); }}>
    <FormRow title="Name" id="mrename" error={p.nameError ?? ""} note={null}><input id="mrename" maxLength={MAX_SERVER_NAME} autoComplete="off" spellCheck={false} autoFocus defaultValue={edit} disabled={p.busy}
      onChange={e => p.changeName(e.currentTarget.value)} onKeyDown={e => { if (e.key === "Escape") p.cancelRename(); }} /></FormRow>
    <FormEnd submit="Save" busy={p.busy ? "Saving…" : null} ready={true} error="" cancel={p.cancelRename} />
  </form>;
}

/// How Thingy reaches the server, with no secret: an HTTP server's sign-in, which it can
/// change, or a stdio server's command, variables, place and process.
function Connection({ p }: { p: Props }) {
  const transport = p.server.transport;
  const local = isLocalMcp(p.server.id);
  if (!transport || transport.kind === "unknown") return null;

  if (transport.kind === "stdio") {
    const process = p.server.process ? processLine(p.server.process) : null;
    return <><div className="dsec">Connection</div><div className="dform dconn">
      <Fact title="Command"><span className="dmono">{joinCommandLine(transport.command, transport.args)}</span></Fact>
      {transport.env.length > 0 && <Fact title="Environment"><span className="dmono">{transport.env.join(", ")}</span></Fact>}
      {!!transport.secrets?.length && <Fact title="Secrets"><span className="dmono">{transport.secrets.join(", ")}</span></Fact>}
      {local ? <Fact title="Location">Local (this computer only)</Fact> : transport.place !== "mac" && <Fact title="Runs on">{placeLabel(transport.place)}</Fact>}
      {transport.hosted && <>
        <Fact title="User"><span className="dmono">{transport.hosted.user}</span></Fact>
        <Fact title="Folder"><span className="dmono">{transport.hosted.folder}</span></Fact>
        <Fact title="Source"><span className="dmono">{p.server.url}</span></Fact>
      </>}
      {process && <Fact title="Status">{process.kind === "error" ? <span className="derr" role="alert">{process.text}</span> : process.text}</Fact>}
    </div>
    {!local && transport.place === "mac" && <ComputerSetting key={p.server.id} computer={transport.computer ?? null} p={p} />}</>;
  }

  const edit = p.authEdit, failed = p.authError?.field === "form" ? p.authError.message : "";
  return <>
    {local && <Setting title="Location" value="Local (this computer only)">{null}</Setting>}
    {!edit
      ? <Setting title="Sign-in" value={authSummary(transport.auth)}>
          {p.waiting ? <span className="dmuted"><Spinner /> Waiting for browser…</span>
            : <IconAction icon="edit" label="Change sign-in" disabled={p.busy} run={p.startAuth} />}
        </Setting>
      : <form className="dfrows" onSubmit={e => { e.preventDefault(); p.saveAuth(); }}>
          <AuthFields auth={edit} error={p.authError} busy={p.busy} prefix="ma" change={p.changeAuth} />
          <FormEnd submit="Save and connect" busy={p.busy ? "Connecting…" : null} ready={true} error={failed} cancel={p.cancelAuth} />
        </form>}
  </>;
}

/// The computer a server runs on, which the user can change to another of theirs.
function ComputerSetting({ computer, p }: { computer: McpComputer | null; p: Props }) {
  const [open, setOpen] = useState(false);
  if (open) return <ComputerForm computer={computer} p={p} close={() => setOpen(false)} />;

  return <Setting title="Runs on" value={computer?.name ?? "The Mac that linked last"}>
    <IconAction icon="edit" label="Change computer" disabled={p.busy} run={() => setOpen(true)} />
  </Setting>;
}

function ComputerForm({ computer, p, close }: { computer: McpComputer | null; p: Props; close(): void }) {
  const computers = useComputers();
  const [typed, setTyped] = useState(computer?.id ?? "");
  const picked = computers.some(item => item.id === typed) ? typed : "";
  const save = async () => { if (await p.saveComputer(picked)) close(); };

  return <form className="dfrows" onSubmit={e => { e.preventDefault(); void save(); }}>
    <FormRow title="Runs on" id="mcomputer" error="" note="It starts there now, so Thingy has to be open on it.">
      <span className="dfrow-pick"><select id="mcomputer" value={picked} disabled={p.busy} onChange={e => setTyped(e.currentTarget.value)}>
        {!picked && <option value="" disabled>Pick a computer</option>}
        {computers.map(item => <option key={item.id} value={item.id}>{item.this_device ? `${item.name} (this Mac)` : item.name}</option>)}
      </select><Icon name="caretDown" size={14} /></span>
    </FormRow>
    <FormEnd submit="Save and connect" busy={p.busy ? "Connecting…" : null} ready={picked !== "" && picked !== computer?.id} error="" cancel={close} />
  </form>;
}

function Setting({ title, value, children }: { title: string; value: string; children: ReactNode }) {
  return <div className="dserver-setting"><span className="dmuted">{title}</span><span>{value}</span>{children}</div>;
}

function ProxySettings({ p }: { p: Props }) {
  const [draft, setDraft] = useState<ProxyDraft | null>(null);
  const transport = p.server.transport;
  const local = isLocalMcp(p.server.id);
  if (transport?.kind !== "http") return null;
  const current = transport.proxy ?? null;
  const oauth = p.server.sign_in || transport.auth.kind === "oauth";
  const busy = p.busy || p.waiting || p.authEdit !== null;
  const save = async (value: ProxyDraft) => {
    if (await p.saveProxy(value)) setDraft(null);
  };

  if (draft === null || oauth || current === "Managed by server") {
    return <Setting title="Proxy" value={oauth ? "Unavailable with OAuth" : current ?? "Off"}>
      {!oauth && current !== "Managed by server" && <div className="dline">
        <IconAction icon={current ? "edit" : "plus"} label={current ? "Change proxy" : "Add proxy"} disabled={busy} run={() => setDraft(current ? proxyDraftOf(transport) : { kind: "custom", url: "" })} />
        {current && <IconAction icon="remove" label="Remove proxy" disabled={busy} run={() => void save({ kind: "none" })} />}
      </div>}
    </Setting>;
  }

  const proxy: ProxyDraft = draft.kind === "custom" ? { kind: "custom", url: draft.url.trim() } : draft;
  const ready = proxy.kind !== "custom" || proxy.url !== "";

  return <form className="dfrows" onSubmit={event => { event.preventDefault(); if (ready) void save(proxy); }}>
    <ProxyChoice proxy={draft} rayfish={local ? null : p.rayfish} openRayfish={p.openRayfish} tailscale={local ? null : p.tailscale} openTailscale={p.openTailscale} oauth={false} error="" busy={busy} change={setDraft} />
    <FormEnd submit="Save and connect" busy={busy ? "Connecting…" : null} ready={ready} error="" cancel={() => setDraft(null)} />
  </form>;
}

function Fact({ title, children }: { title: string; children: ReactNode }) {
  return <div className="dfact"><span>{title}</span><span>{children}</span></div>;
}

/// The server's tools grouped by what it says each does, then those Thingy cannot use.
function Grouped({ tools, perms, p }: { tools: McpTools; perms: AppTools; p: Props }) {
  const known = new Set(perms.tools.map(tool => tool.name)), unusable = tools.tools.filter(tool => !known.has(tool.name));
  return <>{groupTools(perms).map(group => <div key={group.kind}><div className="dsec">{group.title}</div>
    {group.tools.map(permission => {
      const tool = tools.tools.find(item => item.name === permission.name);
      if (!tool) return null;
      if (!tool.enabled) return <Row key={tool.name} tool={tool} p={p} />;
      return <ToolRow key={tool.name} tools={perms} tool={permission} label={label(tool.name)} p={p.actions} extra={<Switch tool={tool} p={p} />} />;
    })}
    </div>)}
    {unusable.length > 0 && <><div className="dsec">Not usable</div>{unusable.map(tool => <Row key={tool.name} tool={tool} p={p} />)}</>}</>;
}

function Row({ tool, p }: { tool: ListedTool; p: Props }) {
  const name = label(tool.name);
  return <div className={`daction${tool.usable ? "" : " off"}`} title={tool.description || undefined}><span>{name}{!tool.usable && <small>Same name as another tool</small>}</span><Switch tool={tool} p={p} /></div>;
}

function Switch({ tool, p }: { tool: ListedTool; p: Props }) {
  return <button className="dswitch" type="button" role="switch" aria-label={`Use ${label(tool.name)}`} aria-checked={tool.usable && tool.enabled} disabled={!tool.usable || p.busy} onClick={() => p.toggle(tool.name)} />;
}
