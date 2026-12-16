import test from "node:test";
import assert from "node:assert/strict";
import { endTool, layout, mergeSteps, replyHtml, savedSteps, startTool, stopTools, think, toolSteps, write, type TurnBlock, type TurnStep } from "../src/chat/turn-steps-state.ts";

const tool = (id: string) => ({ id, name: "search_mail", label: "Search mail", state: "run" as const });

/// A live turn that thinks, writes, calls a tool, thinks again and writes again.
function streamed(): TurnStep[] {
  const steps: TurnStep[] = [];
  think(steps, "First ", 0);
  think(steps, "look.", 100);
  write(steps, 0, "<p>Progress</p>", 1000);
  write(steps, 0, "<p>Progress so far.</p>", 1100);
  startTool(steps, tool("a"), 2000);
  endTool(steps, "a", true);
  think(steps, "Check again.", 3000);
  write(steps, 1, "<p>Second pass done.</p>", 4000);
  return steps;
}

/// What the blocks show, one word per row.
const shown = (blocks: TurnBlock[]) => blocks.map(block => block.kind === "text" ? `text ${block.html}` : `${block.key}: ${block.rows.map(row => row.kind === "thinking" ? `thinking ${row.thought.text}` : `tool ${row.step.id}`).join(", ")}`);

test("a live turn keeps each step where it happened", () => {
  const steps = streamed();
  assert.deepEqual(steps.map(step => step.kind), ["thinking", "text", "tool", "thinking", "text"]);
  assert.deepEqual(steps.map(step => step.kind === "thinking" ? step.thought.ms : null), [1000, null, null, 1000, null]);
  assert.equal(replyHtml(steps), "<p>Progress so far.</p><p>Second pass done.</p>");
});

test("open steps show in order between the texts", () => {
  assert.deepEqual(shown(layout(streamed(), false, true)), [
    "start: thinking First look.",
    "text <p>Progress so far.</p>",
    "after:text:0: tool a, thinking Check again.",
    "text <p>Second pass done.</p>",
  ]);
});

test("a folded finished turn shows its texts apart", () => {
  assert.deepEqual(shown(layout(streamed(), false, false)), ["start: ", "text <p>Progress so far.</p>", "text <p>Second pass done.</p>"]);
});

test("a running turn keeps every call where it ran between its thoughts", () => {
  const steps: TurnStep[] = [];
  think(steps, "One.", 0);
  startTool(steps, tool("a"), 1000);
  endTool(steps, "a", true);
  think(steps, "Two.", 2000);
  startTool(steps, tool("b"), 3000);
  endTool(steps, "b", false);
  think(steps, "Three.", 4000);
  startTool(steps, tool("c"), 5000);
  assert.deepEqual(shown(layout(steps, true, false)), ["start: thinking One., tool a, thinking Two., tool b, thinking Three., tool c"]);
  assert.deepEqual(toolSteps(steps).map(step => step.state), ["ok", "bad", "run"]);

  write(steps, 0, "<p>Done.</p>", 6000);
  assert.deepEqual(shown(layout(steps, true, false)), ["start: thinking One., tool a, thinking Two., tool b, thinking Three., tool c", "text <p>Done.</p>"]);
  assert.deepEqual(shown(layout(steps, false, false)), ["start: ", "text <p>Done.</p>"]);
  assert.deepEqual(shown(layout(steps, false, true)), ["start: thinking One., tool a, thinking Two., tool b, thinking Three., tool c", "text <p>Done.</p>"]);
});

test("a running turn shows the calls before and after its texts", () => {
  const steps = streamed().slice(0, 3);
  startTool(steps, tool("b"), 2500);
  assert.deepEqual(shown(layout(steps, true, false)), ["start: thinking First look.", "text <p>Progress so far.</p>", "after:text:0: tool a, tool b"]);
});

test("a finished turn without tools keeps its thoughts", () => {
  const steps: TurnStep[] = [];
  think(steps, "Easy.", 0);
  write(steps, 0, "<p>Yes.</p>", 10);
  assert.deepEqual(shown(layout(steps, false, false)), ["start: thinking Easy.", "text <p>Yes.</p>"]);
});

test("calls still running when the turn ends did not finish", () => {
  const steps: TurnStep[] = [];
  startTool(steps, tool("a"), 0);
  stopTools(steps);
  assert.deepEqual(steps.map(step => step.kind === "tool" ? step.step.state : null), ["stop"]);
});

test("a saved turn leaves out quiet calls and joins the thinking they split", () => {
  const steps = savedSteps([
    { kind: "thinking", text: "First look." },
    { kind: "tool", name: "suggest_replies", success: true },
    { kind: "thinking", text: "More." },
    { kind: "text", html: "<p>Progress so far.</p>" },
    { kind: "tool", name: "search_mail", success: false },
    { kind: "text", html: "" },
  ], (call: { name: string; success: boolean }) => call.name === "suggest_replies" ? null : { id: "", name: call.name, label: call.name, state: call.success ? "ok" : "bad" });
  assert.deepEqual(steps, [
    { kind: "thinking", thought: { text: "First look.\n\nMore.", start: 0, ms: null, touched: false, open: false, ended: false } },
    { kind: "text", segment: null, html: "<p>Progress so far.</p>" },
    { kind: "tool", step: { id: "", name: "search_mail", label: "search_mail", state: "bad" } },
  ]);
});

test("the server's copy keeps what the reader did to a thought", () => {
  const live = streamed();
  const first = live[0];
  if (first.kind !== "thinking") throw new Error("the turn starts with a thought");
  first.thought.open = true;
  const fresh = savedSteps([{ kind: "thinking", text: "First look." }, { kind: "text", html: "<p>Progress so far.</p>" }], () => null);
  const merged = mergeSteps(live, fresh);
  assert.deepEqual(merged[0], { kind: "thinking", thought: { text: "First look.", start: 0, ms: 1000, touched: false, open: true, ended: false } });
  assert.equal(merged[1], fresh[1]);
});
