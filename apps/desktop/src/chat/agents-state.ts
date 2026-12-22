// What the card of a turn's agents says, from their rows.
import { plural } from "../ui/format.ts";
import type { Step } from "../ui/turn.ts";

/// What the card's head counts: "1 done, 2 running", with failures and stops.
export function tally(states: readonly Step["state"][]): string {
  const count = (state: Step["state"]) => states.filter(each => each === state).length;
  const parts: readonly [number, string][] = [[count("ok"), "done"], [count("run"), "running"], [count("bad"), "failed"], [count("stop"), "stopped"]];
  return parts.flatMap(([n, word]) => n ? [`${n} ${word}`] : []).join(", ");
}

/// Whether the card starts folded to its head: every one of several agents
/// ended well.
export function foldsAgents(states: readonly Step["state"][]): boolean {
  return states.length > 1 && states.every(state => state === "ok");
}

/// The line under an agent's title: its latest call while it runs, else how
/// it ended. `calls` are its calls' labels and states, in order.
export function nowLine(state: Step["state"], summary: string | null, calls: readonly { label: string; state: Step["state"] }[]): string {
  const report = summary?.split("\n").find(line => line.trim())?.trim() ?? null;
  switch (state) {
    case "run": return (calls.findLast(call => call.state === "run") ?? calls.at(-1))?.label ?? "Starting";
    case "ok": return report ?? "Done";
    case "bad": return report ?? "Failed";
    case "stop": return "Stopped";
  }
}

export const stepCount = (n: number) => n ? plural(n, "step", "steps") : "";
