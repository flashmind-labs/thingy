// Domain types, validation schemas and formatting for runtime memory backend
// selection, portable JSON import/export and cross-backend memory copying.
import { z } from "zod";

export type MemoryBackendKind = "native" | "honcho" | "hindsight";

export interface MemoryBackendSettings {
  backend: MemoryBackendKind;
  honcho_base_url: string;
  honcho_workspace_prefix: string;
  honcho_save_messages: boolean;
  honcho_timeout_ms: number;
  honcho_max_cosine_distance: number;
  honcho_has_key: boolean;
  honcho_key_last4: string | null;
  /** Whether the server has a Hindsight server to offer. */
  hindsight_available: boolean;
}

export type PortableMemoryScope =
  | { kind: "user" }
  | { kind: "machine"; id: string; name: string | null }
  | { kind: "project"; name: string }
  | { kind: "account"; app: string };

export interface ExportedMemory {
  content: string;
  scope: PortableMemoryScope;
  category: string;
  source: string;
  valid_from: string | null;
  valid_until: string | null;
  quote: string | null;
  at: string | null;
  kind: string | null;
}

export interface MemoryExport {
  version: number;
  backend: MemoryBackendKind;
  exported_at: string;
  memories: ExportedMemory[];
}

export interface MemoryImportReport {
  imported: number;
  skipped_duplicates: number;
  omitted_metadata: number;
}

export interface SavedMemoryExport {
  path: string;
  backend: MemoryBackendKind;
  count: number;
}

export type ParseImportFileResult =
  | { ok: true; memories: ExportedMemory[] }
  | { ok: false; error: string };

const backendKindSchema = z.enum(["native", "honcho", "hindsight"]);

export const backendSettingsSchema = z.object({
  backend: backendKindSchema,
  honcho_base_url: z.string(),
  honcho_workspace_prefix: z.string(),
  honcho_save_messages: z.boolean(),
  honcho_timeout_ms: z.number().int().positive(),
  honcho_max_cosine_distance: z.number().min(0).max(1),
  honcho_has_key: z.boolean(),
  honcho_key_last4: z.string().nullable().default(null),
  hindsight_available: z.boolean().default(false),
});

const portableScopeSchema: z.ZodType<PortableMemoryScope> = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("user") }),
  z.object({
    kind: z.literal("machine"),
    id: z.string().min(1),
    name: z.string().nullable().default(null),
  }),
  z.object({ kind: z.literal("project"), name: z.string().min(1) }),
  z.object({ kind: z.literal("account"), app: z.string().min(1) }),
]);

const exportedMemoryInputSchema = z.object({
  content: z.string().trim().min(1),
  scope: portableScopeSchema.default({ kind: "user" }),
  category: z.string().default(""),
  source: z.string().default("user"),
  valid_from: z.string().nullable().default(null),
  valid_until: z.string().nullable().default(null),
  quote: z.string().nullable().default(null),
  at: z.string().nullable().default(null),
  kind: z.string().nullable().default(null),
});

export const memoryExportSchema: z.ZodType<MemoryExport> = z.object({
  version: z.number().int().positive(),
  backend: backendKindSchema,
  exported_at: z.string(),
  memories: z.array(exportedMemoryInputSchema),
});

export const importReportSchema: z.ZodType<MemoryImportReport> = z.object({
  imported: z.number().int().nonnegative(),
  skipped_duplicates: z.number().int().nonnegative(),
  omitted_metadata: z.number().int().nonnegative().default(0),
});

export const savedMemoryExportSchema: z.ZodType<SavedMemoryExport> = z.object({
  path: z.string().min(1),
  backend: backendKindSchema,
  count: z.number().int().nonnegative(),
});

export const DEFAULT_BACKEND_SETTINGS: MemoryBackendSettings = {
  backend: "native",
  honcho_base_url: "https://api.honcho.dev",
  honcho_workspace_prefix: "thingy",
  honcho_save_messages: true,
  honcho_timeout_ms: 5000,
  honcho_max_cosine_distance: 0.65,
  honcho_has_key: false,
  honcho_key_last4: null,
  hindsight_available: false,
};

export function parseBackendSettings(raw: unknown): MemoryBackendSettings | null {
  const parsed = backendSettingsSchema.safeParse(raw);
  return parsed.success ? parsed.data : null;
}

const BACKEND_LABELS: Record<MemoryBackendKind, string> = {
  native: "Built-in",
  honcho: "Honcho",
  hindsight: "Hindsight",
};

export function backendLabel(kind: MemoryBackendKind): string {
  return BACKEND_LABELS[kind];
}

/** The backends memories can be copied from into the active one. */
export function copySources(settings: MemoryBackendSettings): MemoryBackendKind[] {
  const usable: Record<MemoryBackendKind, boolean> = {
    native: true,
    honcho: settings.honcho_has_key,
    hindsight: settings.hindsight_available,
  };

  return (["native", "honcho", "hindsight"] as const).filter(kind => kind !== settings.backend && usable[kind]);
}

/** Whether a memory's text can be changed in place. */
export function supportsEdit(kind: MemoryBackendKind): boolean {
  return kind !== "honcho";
}

/** Whether the graph and improvement runs exist, which only the built-in store has. */
export function supportsGraph(kind: MemoryBackendKind): boolean {
  return kind === "native";
}

export function exportFilename(today: string, backend: MemoryBackendKind): string {
  return `thingy-memories-${backend}-${today}.json`;
}

export function serializeMemoryExport(bundle: MemoryExport): string {
  return `${JSON.stringify(bundle, null, 2)}\n`;
}

function parsedTimestampMs(raw: string | null): number | null {
  if (raw === null || raw.trim() === "") return null;
  const ms = Date.parse(raw);
  return Number.isNaN(ms) ? null : ms;
}

/**
 * Slices imported memories into newest-first chunks of `chunkSize`, ordered from the oldest
 * chunk to the newest chunk so multi-request imports upload older chunks first while preserving
 * newest-first tie order inside each chunk for the server's per-request oldest-first sort.
 */
export function orderImportChunks(memories: ExportedMemory[], chunkSize = 500): ExportedMemory[][] {
  if (memories.length === 0) return [];
  const size = Math.max(1, Math.floor(chunkSize));
  const indexed = memories.map((memory, index) => ({
    memory,
    index,
    ms: parsedTimestampMs(memory.at),
  }));
  indexed.sort((a, b) => {
    if (a.ms !== null && b.ms !== null) {
      if (b.ms !== a.ms) return b.ms - a.ms;
      return a.index - b.index;
    }
    if (a.ms !== null) return -1;
    if (b.ms !== null) return 1;
    return a.index - b.index;
  });

  const chunks: ExportedMemory[][] = [];
  for (let offset = 0; offset < indexed.length; offset += size) {
    chunks.push(indexed.slice(offset, offset + size).map(entry => entry.memory));
  }
  chunks.reverse();
  return chunks;
}

/// Parses a JSON file containing either a `{ version, memories: [...] }` export bundle
/// or a direct array `[...]` of exported memory objects.
export function parseImportFile(jsonText: string): ParseImportFileResult {
  let raw: unknown;
  try {
    raw = JSON.parse(jsonText);
  } catch {
    return { ok: false, error: "Selected file is not valid JSON." };
  }

  const candidateList: unknown = Array.isArray(raw)
    ? raw
    : typeof raw === "object" && raw !== null && "memories" in raw
      ? (raw as { memories: unknown }).memories
      : null;

  if (!Array.isArray(candidateList)) {
    return { ok: false, error: "Expected a memory export JSON object with a 'memories' list." };
  }
  if (candidateList.length === 0) {
    return { ok: false, error: "The selected export file contains no memories." };
  }
  if (candidateList.length > 10000) {
    return { ok: false, error: "Cannot import more than 10,000 memories in one file." };
  }

  const validated = z.array(exportedMemoryInputSchema).safeParse(candidateList);
  if (!validated.success) {
    const issue = validated.error.issues[0];
    const where = issue && issue.path.length > 0 ? ` at item ${String(issue.path[0])}` : "";
    return { ok: false, error: `Invalid memory entry${where}: each memory needs non-empty content and a valid scope.` };
  }

  return { ok: true, memories: validated.data };
}

export function formatImportReport(report: MemoryImportReport, actionLabel: string): string {
  const noun = report.imported === 1 ? "memory" : "memories";
  const details: string[] = [];

  if (report.skipped_duplicates > 0) {
    const dupNoun = report.skipped_duplicates === 1 ? "duplicate" : "duplicates";
    details.push(`${report.skipped_duplicates} ${dupNoun} skipped`);
  }
  if (report.omitted_metadata > 0) {
    const metaNoun = report.omitted_metadata === 1 ? "item" : "items";
    details.push(`native dates or categories omitted on ${report.omitted_metadata} ${metaNoun}`);
  }

  const suffix = details.length > 0 ? ` (${details.join(", ")})` : "";
  return `${actionLabel} ${report.imported} ${noun}${suffix}.`;
}
