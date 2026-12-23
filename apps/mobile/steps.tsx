import { memo, useState } from "react";
import { z } from "zod";
import {
  AgentsCard,
  WorkStepRow,
  WorkStepsRow,
} from "../desktop/src/chat/step-rows.tsx";
import { stepRow, stepsRow } from "../desktop/src/chat/step-rows-state.ts";
import {
  AgentTurnHeading,
  turnHeading,
} from "../desktop/src/chat/turn-heading-view.tsx";
import { layout } from "../desktop/src/chat/turn-steps-state.ts";
import {
  QUIET_TOOLS,
  SPAWN_AGENT,
  stepLabel,
} from "../desktop/src/chat/tools.ts";
import type { AgentRun, Step as Row } from "../desktop/src/ui/turn.ts";
import { Products } from "./cards";
import type { Calls, Step } from "./threads";

const text = z.string().nullish().catch(null);
/// A `spawn_agent` result, as the server writes it.
const agentResult = z.object({
  type: z.literal("agent"),
  task: z.string(),
  title: text,
  model: text,
  ms: z.number().nullish().catch(null),
  status: z.enum(["running", "done", "failed", "stopped"]),
  summary: text,
  steps: z
    .array(
      z.object({
        name: z.string(),
        description: text,
        output: text,
        state: z.string(),
      }),
    )
    .catch([]),
});
type AgentResult = z.infer<typeof agentResult>;
const AGENT_STATES: Record<AgentResult["status"], Row["state"]> = {
  done: "ok",
  failed: "bad",
  running: "stop",
  stopped: "stop",
};

function agentOf(step: Step): AgentResult | null {
  if (step.name !== SPAWN_AGENT) return null;
  try {
    return agentResult.safeParse(JSON.parse(step.output)).data ?? null;
  } catch {
    return null;
  }
}

function agentRun(agent: AgentResult): AgentRun {
  return {
    title: agent.title || agent.task.split("\n")[0],
    task: agent.task,
    model: agent.model || null,
    ms: agent.ms ?? null,
    began: null,
    summary: agent.summary || null,
    steps: agent.steps
      .filter((call) => !QUIET_TOOLS.has(call.name))
      .map((call) => ({
        id: "",
        name: call.name,
        label: stepLabel(call.name, call.description || null),
        state: call.state === "done" ? "ok" : "bad",
        agent: null,
        args: null,
        output: call.output ?? "",
      })),
  };
}

/// A call as the desktop's rows take it. One with no result yet runs, or
/// did not finish once the reply ended.
function row(step: Step, calls: Calls, running: boolean): Row {
  const call = calls.get(step.call_id);
  const agent = step.pending ? null : agentOf(step);
  const ended = agent
    ? AGENT_STATES[agent.status]
    : step.success
      ? "ok"
      : "bad";
  return {
    id: step.call_id,
    name: step.name,
    label: stepLabel(step.name, call?.label || agent?.title || null),
    state: step.pending ? (running ? "run" : "stop") : ended,
    agent: agent && agentRun(agent),
    args: call?.args || null,
    output: step.pending ? null : step.output,
  };
}

/// The most calls of a reply that show without opening them.
const FEW = 5;

/// A turn's tool calls, folded under one line, as the desktop shows them.
export const Steps = memo(function Steps({
  steps,
  calls,
  running,
}: {
  steps: Step[];
  calls: Calls;
  running: boolean;
}) {
  const [toggled, toggle] = useState(false);
  const rows = steps
    .filter((step) => !QUIET_TOOLS.has(step.name))
    .map((step) => ({
      kind: "tool" as const,
      step: row(step, calls, running),
    }));
  // Few calls show as they are; many fold under one line.
  const details = localStorage.getItem("details");
  const shown = details === null ? rows.length <= FEW : details === "full";
  const open = shown !== toggled;
  const work = layout(rows, running, open).find((b) => b.kind === "work");
  // The line that folds a couple of rows says no more than they do.
  const heading =
    work?.fold &&
    !(open && details === null && rows.length <= FEW) &&
    turnHeading({
      state: "working",
      start: null,
      ms: null,
      stats: work.fold.summary,
      turn: "steps",
      opened: open,
    });
  return (
    <>
      {steps
        .filter((s) => s.success && s.name === "show_products")
        .map((s) => (
          <Products group key={s.call_id} source={s.output} />
        ))}
      {work && rows.length > 0 && (
        <div className="tools dcoderlog phone-steps">
          {heading && (
            <AgentTurnHeading
              value={heading}
              onToggle={() => toggle((on) => !on)}
            />
          )}
          {work.rows.map((each) => {
            switch (each.kind) {
              case "thinking":
                return null;
              case "tool": {
                const shown = stepRow(each.step, each.index, null);
                return <WorkStepRow key={shown.key} step={shown} />;
              }
              case "tools": {
                const group = stepsRow(each.steps, each.index, null);
                return <WorkStepsRow key={group.key} group={group} />;
              }
              case "agents":
                return (
                  <AgentsCard
                    key={"agents:" + each.steps[0].id}
                    steps={each.steps.map((s) => stepRow(s, each.index, null))}
                  />
                );
            }
          })}
        </div>
      )}
    </>
  );
});
