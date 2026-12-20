import { z } from "zod";
import { graphLinks, type Link, type Mention } from "./memory-graph-state.ts";
import type { Memory } from "./memories.ts";

export const auditSchema = z.object({ links: graphLinks, reviewed: z.array(z.string()) });
export type Audit = z.infer<typeof auditSchema>;
export type Endpoint = Pick<Mention, "kind" | "name"> & { id: string | null };
export type Relation = { subject: Endpoint | null; predicate: string; object: Endpoint | null };
export type Entry = { memory: Memory; scope: string; link: Link | null; reviewed: boolean };

export function auditEntries(memories: Memory[], audit: Audit, scopeOf: (id: string) => string): Entry[] {
  const links = new Map(audit.links.map(link => [link.id, link]));
  const reviewed = new Set(audit.reviewed);
  return memories.filter(m => m.kind !== "action" && m.kind !== "event").map(memory => {
    const link = links.get(memory.id) ?? null;
    return { memory, scope: link?.scope ?? scopeOf(memory.id), link, reviewed: reviewed.has(memory.id) };
  });
}

export function endpoint(mention: Mention | null): Endpoint | null {
  return mention && { id: mention.id, name: mention.name, kind: mention.kind };
}

export function choices(entries: Entry[], scope: string) {
  const options = new Map<string, { mention: Mention; example: string; names: Set<string>; count: number }>();
  for (const { link, memory } of entries) {
    if (!link || link.scope !== scope) continue;
    for (const mention of [link.subject, link.object]) {
      if (!mention) continue;
      const option = options.get(mention.id) ?? { mention, example: memory.content, names: new Set<string>(), count: 0 };
      for (const name of [mention.name, ...mention.aliases]) option.names.add(name);
      option.count++;
      options.set(mention.id, option);
    }
  }
  return [...options.values()].sort((a, b) => a.mention.name.localeCompare(b.mention.name));
}

export function batches(entries: Entry[]) {
  const scopes = new Map<string, string[]>();
  const result: string[][] = [];
  for (const { memory, scope, reviewed } of entries) {
    if (reviewed) continue;
    let group = scopes.get(scope);
    if (!group || group.length === 16) {
      group = [];
      result.push(group);
      scopes.set(scope, group);
    }
    group.push(memory.id);
  }
  return result;
}
