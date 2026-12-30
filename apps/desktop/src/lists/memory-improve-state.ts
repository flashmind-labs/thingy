import { z } from "zod";
import { graphLinks } from "./memory-graph-state.ts";

export const auditSchema = z.object({ links: graphLinks, reviewed: z.array(z.string()) });
export const runSchema = z.object({
  id: z.string(), automatic: z.boolean(), sources: z.boolean(),
  source_reads: z.number(), source_unavailable: z.boolean(),
  status: z.enum(["queued", "running", "pausing", "paused", "completed", "failed", "unknown"]),
  started: z.string(), updated: z.string(), batches: z.number(),
  total: z.number(), relations: z.number(), observations: z.number(),
  folded: z.number().default(0), pruned: z.number().default(0), skipped: z.number(),
  can_undo: z.boolean().default(false), undone: z.boolean().default(false),
  activity: z.array(z.object({ at: z.string(), message: z.string(), memory_id: z.string().nullable() })),
});
export type Run = z.infer<typeof runSchema>;
export type Audit = z.infer<typeof auditSchema>;
export const labels = {
  queued: "Queued", running: "Running", pausing: "Pausing after this batch",
  paused: "Paused", completed: "Completed", failed: "Failed", unknown: "Unknown status",
} satisfies Record<Run["status"], string>;

export function active(run: Run) {
  return run.status === "running" || run.status === "queued" || run.status === "pausing";
}

export function progress(run: Run) {
  return run.relations + run.observations + run.folded + run.pruned + run.skipped;
}
