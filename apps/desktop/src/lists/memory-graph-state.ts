import { z } from "zod";
import type { Memory } from "./memories.ts";

export const entityKind = z.enum(["person", "organization", "project", "place", "pet", "thing"]);
const entity = z.object({
  id: z.string(), name: z.string(), kind: entityKind,
  aliases: z.array(z.string()),
});

export const graphLinks = z.array(z.object({
  id: z.string(), scope: z.string(), subject: entity.nullable(), predicate: z.string(), object: entity.nullable(),
}));

export type Link = z.infer<typeof graphLinks>[number];
export type Mention = z.infer<typeof entity>;
export type GraphKind = Mention["kind"] | "fact" | "you";
export interface GraphNode {
  id: string;
  name: string;
  aliases: Set<string>;
  kind: GraphKind;
  scope: string;
  facts: Connection[];
}
export interface Connection {
  memory: Memory;
  link: Link;
  from: string;
  to: string;
}

export const colors: Record<GraphKind, string> = {
  person: "#9b8bea", organization: "#4cb9ae", project: "#729de0", place: "#e5aa54",
  pet: "#dd86a1", thing: "#8bb66f", fact: "#8894a8", you: "#9b8bea",
};

/// One edge per source fact, including parallel relationships. A fact with no
/// named object ends in a small fact node instead of inventing an entity.
export function buildGraph(links: Link[], memories: Memory[]) {
  const saved = new Map(memories.map(m => [m.id, m]));
  const nodes = new Map<string, GraphNode>();
  const edges: Connection[] = [];

  function node(id: string, name: string, kind: GraphKind, scope: string, mention: Mention | null) {
    const entry: GraphNode = nodes.get(id) ?? { id, name, kind, scope, aliases: new Set(), facts: [] };
    if (mention) {
      for (const alias of [name, ...mention.aliases]) if (alias !== entry.name) entry.aliases.add(alias);
    }
    nodes.set(id, entry);
    return entry;
  }

  for (const link of links) {
    const memory = saved.get(link.id);
    if (!memory) continue;
    const { subject, object, scope } = link;
    const source = subject ? node(subject.id, subject.name, subject.kind, scope, subject)
      : node(`scope:${scope}`, scope ? "Context" : "You", "you", scope, null);
    const target = object ? node(object.id, object.name, object.kind, scope, object)
      : node(`fact:${link.id}`, memory.content, "fact", scope, null);
    const edge = { memory, link, from: source.id, to: target.id };
    edges.push(edge);
    source.facts.push(edge);
    if (source !== target) target.facts.push(edge);
  }

  const ordered = [...nodes.values()].sort((a, b) => b.facts.length - a.facts.length || a.name.localeCompare(b.name));
  const first = ordered.find(n => n.kind !== "you" && n.kind !== "fact") ?? ordered[0] ?? null;
  return { nodes, ordered, edges, first };
}

export type Graph = ReturnType<typeof buildGraph>;

export function findNodes(graph: Graph, text: string) {
  const word = text.trim().toLowerCase();
  const matches = (value: string) => value.toLowerCase().includes(word);
  const direct: GraphNode[] = [], related: GraphNode[] = [];
  for (const node of graph.ordered) {
    if (node.kind !== "fact" && [node.name, ...node.aliases].some(matches)) direct.push(node);
    else if (node.facts.some(edge => matches(edge.link.predicate) || matches(edge.memory.content))) related.push(node);
  }
  return [...direct, ...related];
}

export function mergeOptions(graph: Graph, selected: GraphNode) {
  if (selected.kind === "you" || selected.kind === "fact") return [];
  const adjacent = new Set(selected.facts.flatMap(f => [f.from, f.to]));
  return graph.ordered.filter(n => n.kind === selected.kind && n.scope === selected.scope && !adjacent.has(n.id));
}

/// Default cap on neighbor entities shown around a focused hub.
export const DEFAULT_HUB_LIMIT = 30;

/// One or more memories between the same pair of nodes, collapsed into a single
/// graph edge so parallel relationships stay readable.
export interface CollapsedEdge {
  id: string;
  from: string;
  to: string;
  count: number;
  label: string;
  edges: Connection[];
}

export interface VisibleGraph {
  nodes: GraphNode[];
  edges: CollapsedEdge[];
  /// Fact leaf nodes hidden because `showFacts` is off.
  hiddenFacts: number;
  /// Neighbor entities omitted in Focused mode because of `limit`.
  hiddenNeighbors: number;
}

function edgeLabel(predicate: string, count: number): string {
  const short = predicate.length > 26 ? `${predicate.slice(0, 25)}…` : predicate;
  return count > 1 ? `${short} +${count - 1}` : short;
}

/// Computes the nodes and collapsed edges to render for Focused or Full mode.
/// Hides `fact` leaf nodes unless `showFacts` is enabled (or a fact is itself focused),
/// collapses parallel edges between the same two nodes, and caps large focused hubs.
export function visibleGraph(
  graph: Graph,
  options: { focus: string | null; showFacts: boolean; limit: number },
): VisibleGraph {
  const { focus, showFacts, limit } = options;
  const focusNode = focus !== null ? graph.nodes.get(focus) ?? null : null;
  const rawEdges = focus === null ? graph.edges : focusNode?.facts ?? [];
  const keepFacts = showFacts || focusNode?.kind === "fact";

  const hiddenFactIds = new Set<string>();
  const filtered: Connection[] = [];
  for (const edge of rawEdges) {
    const a = graph.nodes.get(edge.from);
    const b = graph.nodes.get(edge.to);
    if (!a || !b) continue;
    if (!keepFacts && (a.kind === "fact" || b.kind === "fact")) {
      if (a.kind === "fact") hiddenFactIds.add(a.id);
      if (b.kind === "fact") hiddenFactIds.add(b.id);
      continue;
    }
    filtered.push(edge);
  }

  // Collapse parallel edges between the same pair of nodes.
  const grouped = new Map<string, Connection[]>();
  for (const edge of filtered) {
    const key = edge.from < edge.to ? `${edge.from}\0${edge.to}` : `${edge.to}\0${edge.from}`;
    const list = grouped.get(key);
    if (list) list.push(edge);
    else grouped.set(key, [edge]);
  }

  let collapsed: CollapsedEdge[] = [];
  for (const [key, list] of grouped) {
    const first = list[0];
    // Orient from focus outward when focused.
    const from = focus !== null && first.to === focus ? first.to : first.from;
    const to = from === first.from ? first.to : first.from;
    collapsed.push({
      id: `pair:${key}`,
      from,
      to,
      count: list.length,
      label: edgeLabel(first.link.predicate, list.length),
      edges: list,
    });
  }

  let hiddenNeighbors = 0;
  const nodeIds = new Set<string>();
  if (focusNode) nodeIds.add(focusNode.id);

  if (focus !== null && !showFacts && collapsed.length > limit) {
    collapsed.sort((a, b) => {
      const na = graph.nodes.get(a.to === focus ? a.from : a.to);
      const nb = graph.nodes.get(b.to === focus ? b.from : b.to);
      return b.count - a.count
        || (nb?.facts.length ?? 0) - (na?.facts.length ?? 0)
        || (na?.name ?? "").localeCompare(nb?.name ?? "");
    });
    hiddenNeighbors = collapsed.length - limit;
    collapsed = collapsed.slice(0, limit);
  }

  for (const edge of collapsed) {
    nodeIds.add(edge.from);
    nodeIds.add(edge.to);
  }

  const nodes = [...nodeIds]
    .map(id => graph.nodes.get(id))
    .filter((node): node is GraphNode => node !== undefined);

  return { nodes, edges: collapsed, hiddenFacts: hiddenFactIds.size, hiddenNeighbors };
}
