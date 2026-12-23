import type { AppPermissions, Level } from "./apps.ts";

/// What a tool does: reads run freely, acts ask first, destroys (sends,
/// deletes, or its server says it destroys) always ask, and the Mac's
/// actions run unless the user says to ask.
export type ToolKind = "reads" | "acts" | "destroys" | "mac";

/// One tool of an app, as `app_tools` sends it. `allowed` is the user's pick
/// to run it without asking under `ask`.
export interface AppTool {
  tool: string;
  name: string;
  label: string;
  kind: ToolKind;
  allowed: boolean;
}

export interface AppTools {
  level: Level;
  tools: AppTool[];
}

/// What one tool does when called, as its row shows it.
export type ToolState = "allow" | "ask" | "off";

export interface ToolGroup {
  kind: ToolKind;
  title: string;
  tools: AppTool[];
}

const TITLES: Record<ToolKind, string> = { reads: "Runs without asking", acts: "Asks first", destroys: "Always asks", mac: "This Mac" };
const ORDER: readonly ToolKind[] = ["mac", "acts", "destroys", "reads"];

/// The tools of a server that does not list them by kind: every action asks first.
export function fromPermissions(permissions: AppPermissions): AppTools {
  return { level: permissions.level, tools: permissions.actions.map(action => ({ tool: action.tool, name: action.tool, label: action.label, kind: "acts", allowed: action.allowed })) };
}

export function stateOf(tools: AppTools, tool: AppTool): ToolState {
  if (tool.kind === "reads") return "allow";
  switch (tools.level) {
    case "read": return "off";
    case "allow": return "allow";
    case "ask": return tool.allowed ? "allow" : "ask";
  }
}

/// The tools by what they do, in the order the page shows them; empty groups are left out.
export function groupTools(tools: AppTools): ToolGroup[] {
  return ORDER.map(kind => ({ kind, title: TITLES[kind], tools: tools.tools.filter(tool => tool.kind === kind) })).filter(group => group.tools.length > 0);
}

/// An app with more tools than this shows a search over them.
export const SEARCH_ABOVE = 10;

/// The tools whose name has every word of `query`; all of them without one.
export function findTools(tools: AppTools, query: string): AppTools {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return { ...tools, tools: tools.tools.filter(tool => words.every(word => tool.label.toLowerCase().includes(word))) };
}

/// Whether setting `tool` to `state` needs the user to confirm first: letting
/// a tool that sends or deletes run without asking.
export function needsConfirm(tools: AppTools, tool: AppTool, state: ToolState): boolean {
  return tool.kind === "destroys" && state === "allow" && stateOf(tools, tool) !== "allow";
}

/// The tools after the user sets `name` to `state`. Asking for one tool of an
/// app that allows everything keeps the others allowed, one by one.
export function chooseTool(tools: AppTools, name: string, state: "allow" | "ask"): AppTools {
  const allowAll = tools.level === "allow";
  return {
    level: tools.level === "read" ? "read" : "ask",
    tools: tools.tools.map(tool => {
      if (tool.kind === "reads") return tool;
      if (tool.tool === name) return { ...tool, allowed: state === "allow" };
      return allowAll ? { ...tool, allowed: true } : tool;
    }),
  };
}

/// What `set_app_permissions` takes as allowed: the acting tools picked to run.
export function allowedTools(tools: AppTools): string[] {
  return tools.tools.filter(tool => tool.kind !== "reads" && tool.allowed).map(tool => tool.tool);
}
