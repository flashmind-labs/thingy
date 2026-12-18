import { Spinner } from "../ui/kit.tsx";
import { RefreshButton, ServerIcon } from "./apps-list-view.tsx";
import type { McpRefresh, McpServer, McpTools } from "./apps.ts";
import { ToolRow, type ToolActions } from "./app-permissions-view.tsx";
import { groupTools, type AppTools } from "./tool-permissions-state.ts";

interface Props {
  server: McpServer; tools: McpTools | null; perms: AppTools | null; error: string; confirming: boolean; busy: boolean; actions: ToolActions;
  /// The server's tools being read again, or why that failed.
  refresh: McpRefresh | null; refreshTools(): void;
  toggle(name: string): void; confirmRemove(): void; cancelRemove(): void; remove(): void;
}
type ListedTool = McpTools["tools"][number];
const label = (name: string) => name.replace(/[_-]/g, " ").trim().replace(/^./, c => c.toUpperCase());
export function McpView(p: Props) {
  const tools = p.tools, count = tools?.tools.filter(tool => tool.enabled).length ?? 0;
  return <><div className="dhead"><ServerIcon server={p.server} /><span className="tt"><b>{p.server.name}</b>{p.refresh?.kind === "failed" ? <small className="derr" role="alert">{p.refresh.message}</small> : <small className="dmono">{p.server.url}</small>}</span><RefreshButton server={p.server} refresh={p.refresh} run={p.refreshTools} /></div><div className="dlist dapps" id="tlist">
    {p.error ? <div className="derr dpad">{p.error}</div> : !tools && <div className="dmuted dpad"><Spinner /></div>}
    {tools && <><div className="dsec dsplit"><span>Tools</span><span>{count} of {tools.tools.length} on</span></div>
      {p.perms ? <Grouped tools={tools} perms={p.perms} p={p} /> : tools.tools.map(tool => <Row key={tool.name} tool={tool} p={p} />)}
      <div className="dmuted dpad dblock">Tools the server marks as read only run without asking; the rest ask first unless you allow them.</div></>}
    <div className="dpad dline">{p.confirming ? <><span className="dmuted">Thingy stops using this server</span><button className="dbtn quiet" disabled={p.busy} onClick={p.cancelRemove}>Cancel</button><button className="dbtn warn" disabled={p.busy} onClick={p.remove}>Remove</button></> : <button className="dbtn warn" disabled={p.busy} onClick={p.confirmRemove}>Remove server</button>}</div>
  </div></>;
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
  return <div className={`daction${tool.usable ? "" : " off"}`} title={tool.description || undefined}><span>{name}{!tool.usable && <small>Too large for Thingy to use</small>}</span><Switch tool={tool} p={p} /></div>;
}

function Switch({ tool, p }: { tool: ListedTool; p: Props }) {
  return <button className="dswitch" type="button" role="switch" aria-label={`Use ${label(tool.name)}`} aria-checked={tool.usable && tool.enabled} disabled={!tool.usable || p.busy} onClick={() => p.toggle(tool.name)} />;
}
