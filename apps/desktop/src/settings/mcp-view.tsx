import { Spinner } from "../ui/kit.tsx";
import type { McpServer, McpTools } from "./apps.ts";
import { ToolRow, type ToolActions } from "./app-permissions-view.tsx";
import { groupTools, type AppTools } from "./tool-permissions-state.ts";

interface Props {
  server: McpServer; tools: McpTools | null; perms: AppTools | null; error: string; asking: string | null; confirming: boolean; busy: boolean; actions: ToolActions;
  toggle(name: string): void; confirmTool(): void; cancelTool(): void; confirmRemove(): void; cancelRemove(): void; remove(): void;
}
type ListedTool = McpTools["tools"][number];
const label = (name: string) => name.replace(/[_-]/g, " ").trim().replace(/^./, c => c.toUpperCase());
export function McpView(p: Props) {
  const tools = p.tools, count = tools?.tools.filter(tool => tool.enabled).length ?? 0;
  return <><div className="dhead"><span className="dalogo">{p.server.name.slice(0, 1).toUpperCase()}</span><span className="tt"><b>{p.server.name}</b><small className="dmono">{p.server.url}</small></span></div><div className="dlist dapps" id="tlist">
    {p.error ? <div className="derr dpad">{p.error}</div> : !tools && <div className="dmuted dpad"><Spinner /></div>}
    {tools && <><div className="dsec dsplit"><span>Tools</span><span className={count > tools.limit ? "over" : undefined}>{count} of {tools.limit} on</span></div>
      {p.perms ? <Grouped tools={tools} perms={p.perms} p={p} /> : tools.tools.map(tool => <Row key={tool.name} tool={tool} tools={tools} p={p} />)}
      <div className="dmuted dpad dblock">Thingy uses up to {tools.limit} tools from a server, so turn on the ones you need. Tools the server marks as read only run without asking; the rest ask first unless you allow them.</div></>}
    <div className="dpad dline">{p.confirming ? <><span className="dmuted">Thingy stops using this server</span><button className="dbtn quiet" disabled={p.busy} onClick={p.cancelRemove}>Cancel</button><button className="dbtn warn" disabled={p.busy} onClick={p.remove}>Remove</button></> : <button className="dbtn warn" disabled={p.busy} onClick={p.confirmRemove}>Remove server</button>}</div>
  </div></>;
}

/// The server's tools grouped by what it says each does; one Thingy cannot use goes with those that ask.
function Grouped({ tools, perms, p }: { tools: McpTools; perms: AppTools; p: Props }) {
  const known = new Set(perms.tools.map(tool => tool.name)), unusable = tools.tools.filter(tool => !known.has(tool.name));
  const groups = groupTools(perms);
  if (unusable.length && !groups.some(group => group.kind === "acts")) groups.push({ kind: "acts", title: "Asks first", tools: [] });
  return <>{groups.map(group => <div key={group.kind}><div className="dsec">{group.title}</div>
    {group.tools.map(permission => {
      const tool = tools.tools.find(item => item.name === permission.name);
      if (!tool) return null;
      if (!tool.enabled || p.asking === tool.name) return <Row key={tool.name} tool={tool} tools={tools} p={p} />;
      return <ToolRow key={tool.name} tools={perms} tool={permission} label={label(tool.name)} p={p.actions} extra={<Switch tool={tool} p={p} />} />;
    })}
    {group.kind === "acts" && unusable.map(tool => <Row key={tool.name} tool={tool} tools={tools} p={p} />)}</div>)}</>;
}

function Row({ tool, tools, p }: { tool: ListedTool; tools: McpTools; p: Props }) {
  const name = label(tool.name);
  if (p.asking === tool.name) return <div className="daction"><span>{name}<small>More than {tools.limit} tools makes replies slower and tool picks worse</small></span><button className="dbtn quiet" onClick={p.cancelTool}>Cancel</button><button className="dbtn pri" disabled={p.busy} onClick={p.confirmTool}>Turn on</button></div>;
  return <div className={`daction${tool.usable ? "" : " off"}`} title={tool.description || undefined}><span>{name}{!tool.usable && <small>Too large for Thingy to use</small>}</span><Switch tool={tool} p={p} /></div>;
}

function Switch({ tool, p }: { tool: ListedTool; p: Props }) {
  return <button className="dswitch" type="button" role="switch" aria-label={`Use ${label(tool.name)}`} aria-checked={tool.usable && tool.enabled} disabled={!tool.usable || p.busy} onClick={() => p.toggle(tool.name)} />;
}
