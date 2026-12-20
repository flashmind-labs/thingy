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
