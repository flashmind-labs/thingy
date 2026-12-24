import test from "node:test";
import assert from "node:assert/strict";
import { nameAgent, endAgent, endTool, heldUp, layout, liveLine, noHoldups, replyHtml, savedSteps, startAgentCall, startTool, stopTools, think, toolSteps, wasCutShort, write, type TurnBlock, type TurnStep } from "../src/chat/turn-steps-state.ts";

const run = (task: string) => ({ title: task, task, model: null, ms: null, began: null, summary: null, steps: [] });
const tool = (id: string) => ({ id, name: "search_mail", label: "Search mail", state: "run" as const, agent: null, args: null, output: null });

/// A live turn that thinks, writes, calls a tool, thinks again and writes again.
function streamed(): TurnStep[] {
  const steps: TurnStep[] = [];
  think(steps, "First ", 0);
  think(steps, "look.", 100);
  write(steps, 0, "<p>Progress</p>", 1000);
  write(steps, 0, "<p>Progress so far.</p>", 1100);
  startTool(steps, tool("a"), 2000);
  endTool(steps, "a", true, "");
  think(steps, "Check again.", 3000);
  write(steps, 1, "<p>Second pass done.</p>", 4000);
  return steps;
}

/// What the blocks show, one word per row, with a box's fold line in brackets.
const shown = (blocks: TurnBlock[]) => blocks.map(block => block.kind === "text" ? `text ${block.html}` : `${block.key}${block.fold ? ` [${block.fold.summary}${block.fold.opened ? ", open" : ""}]` : ""}: ${block.rows.map(row => {
  switch (row.kind) {
    case "thinking": return `thinking ${row.thought.text}`;
    case "tool": return `tool ${row.step.id}`;
    case "agents": return `agents ${row.steps.map(step => step.id).join(" ")}`;
    case "tools": return `tools ${row.steps.map(step => step.id).join(" ")}`;
  }
}).join(", ")}`);

test("a live turn keeps each step where it happened", () => {
  const steps = streamed();
  assert.deepEqual(steps.map(step => step.kind), ["thinking", "text", "tool", "thinking", "text"]);
  assert.deepEqual(steps.map(step => step.kind === "thinking" ? step.thought.ms : null), [1000, null, null, 1000, null]);
  assert.equal(replyHtml(steps), "<p>Progress so far.</p><p>Second pass done.</p>");
});

test("a folded finished turn shows its texts, each run of steps under its line", () => {
  assert.deepEqual(shown(layout(streamed(), "finished")), [
    // A box with no call to hide shows its thought as it is.
    "start: thinking First look.",
    "text <p>Progress so far.</p>",
    "after:text:0 [Thought for 1s · Used 1 tool]: ",
    "text <p>Second pass done.</p>",
  ]);
});

test("a finished turn keeps its failed last call in view, and counts the failures before it", () => {
  const steps: TurnStep[] = [];
  think(steps, "One.", 0);
  startTool(steps, tool("a"), 1000);
  endTool(steps, "a", false, "");
  write(steps, 0, "<p>Trying again.</p>", 2000);
  think(steps, "Two.", 3000);
  startTool(steps, tool("b"), 5000);
  endTool(steps, "b", false, "");
  write(steps, 1, "<p>It failed.</p>", 6000);
  assert.deepEqual(shown(layout(steps, "finished")), [
    "start [Thought for 1s · Used 1 tool (1 failed)]: ",
    "text <p>Trying again.</p>",
    // Nothing else to hide: its thought shows as it is.
    "after:text:0: thinking Two., tool b",
    "text <p>It failed.</p>",
  ]);
});

test("a running turn folds its steps, keeping the call running now", () => {
  const steps: TurnStep[] = [];
  think(steps, "One.", 0);
  startTool(steps, tool("a"), 1000);
  endTool(steps, "a", true, "");
  think(steps, "Two.", 2000);
  startTool(steps, tool("b"), 3000);
  endTool(steps, "b", false, "");
  think(steps, "Three.", 4000);
  startTool(steps, tool("c"), 5000);
  const every = "thinking One., tool a, thinking Two., tool b, thinking Three., tool c";
  assert.deepEqual(shown(layout(steps, "running")), ["start [Thought for 3s · Used 3 tools (1 failed)]: tool c"]);
  assert.deepEqual(toolSteps(steps).map(step => step.state), ["ok", "bad", "run"]);
  // Opened by the reader, it shows every step where it ran, and stays open.
  assert.deepEqual(shown(layout(steps, "running", new Set(["start"]))), [`start [Thought for 3s · Used 3 tools (1 failed), open]: ${every}`]);

  write(steps, 0, "<p>Done.</p>", 6000);
  assert.deepEqual(shown(layout(steps, "running")), ["start [Thought for 3s · Used 3 tools (1 failed)]: tool c", "text <p>Done.</p>"]);
  assert.deepEqual(shown(layout(steps, "finished")), ["start [Thought for 3s · Used 3 tools (1 failed)]: ", "text <p>Done.</p>"]);
  // A turn cut short folds too, keeping only its last call, until the reader opens it.
  assert.deepEqual(shown(layout(steps, "cut_short")), ["start [Thought for 3s · Used 3 tools (1 failed)]: tool c", "text <p>Done.</p>"]);
  assert.deepEqual(shown(layout(steps, "cut_short", new Set(["start"]))), [`start [Thought for 3s · Used 3 tools (1 failed), open]: ${every}`, "text <p>Done.</p>"]);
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
  ], (call: { name: string; success: boolean }) => call.name === "suggest_replies" ? null : { id: "", name: call.name, label: call.name, state: call.success ? "ok" : "bad", agent: null, args: null, output: null });
  assert.deepEqual(steps, [
    { kind: "thinking", thought: { text: "First look.\n\nMore.", start: 0, ms: null, touched: false, open: false, ended: false } },
    { kind: "text", segment: null, html: "<p>Progress so far.</p>" },
    { kind: "tool", step: { id: "", name: "search_mail", label: "search_mail", state: "bad", agent: null, args: null, output: null } },
  ]);
});

test("repeated calls of one tool share a row that counts them", () => {
  const move = (id: string) => ({ id, name: "outlook_move_message", label: "Outlook move message", state: "run" as const, agent: null, args: null, output: null });
  const steps: TurnStep[] = [];
  think(steps, "Clean up.", 0);
  for (let n = 0; n < 22; n++) startTool(steps, move(`m${n}`), 1000 + n);
  endTool(steps, "m3", false, "");
  // A batch says how many items it acts on, so it is a row of its own.
  startTool(steps, { id: "batch", name: "outlook_batch_move_messages", label: "Outlook batch move messages, 20 items", state: "run", agent: null, args: null, output: null }, 2000);
  think(steps, "Again.", 3000);
  startTool(steps, move("later"), 4000);

  const box = layout(steps, "running", new Set(["start"]))[0];
  if (box.kind !== "work") throw new Error("the turn starts with its work");
  const rows = box.rows;
  assert.deepEqual(shown([{ kind: "work", key: "start", fold: null, rows }]), [
    `start: thinking Clean up., tools ${Array.from({ length: 22 }, (_, n) => `m${n}`).join(" ")}, tool batch, thinking Again., tool later`,
  ]);
  // The row sits where the first call ran and keeps each call to open.
  const group = rows[1];
  assert.equal(group.kind, "tools");
  if (group.kind !== "tools") return;
  assert.equal(group.index, 1);
  assert.equal(group.steps.length, 22);
  assert.equal(group.steps[3].state, "bad");
});

test("an agent's calls go inside its step, which keeps its own row and ends with its report", () => {
  const steps: TurnStep[] = [];
  const agent = (id: string, task: string) => ({ id, name: "spawn_agent", label: `Agent: ${task}`, state: "run" as const, agent: run(task), args: null, output: null });
  startTool(steps, agent("a1", "Inbox"), 0);
  startTool(steps, agent("a2", "Inbox"), 1);
  startAgentCall(steps, "a1", tool("a1::c1"), 2);
  startAgentCall(steps, "a2", tool("a2::c1"), 3);
  startAgentCall(steps, "gone", tool("gone::c1"), 4);

  // Two agents on the same task still draw a row each, and a call of an
  // agent not shown goes after the turn's steps.
  assert.deepEqual(shown(layout(steps, "running")), ["start: agents a1 a2, tool gone::c1"]);
  const [first, second] = toolSteps(steps);
  assert.deepEqual(first.agent?.steps.map(call => call.id), ["a1::c1"]);
  assert.deepEqual(second.agent?.steps.map(call => call.id), ["a2::c1"]);

  endTool(steps, "a1::c1", true, "");
  assert.equal(first.agent?.steps[0].state, "ok");
  endAgent(steps, "a1", { ...run("Inbox"), summary: "Moved 3.", steps: [tool("kept")] }, "ok");
  assert.equal(first.state, "ok");
  assert.equal(first.agent?.summary, "Moved 3.");
  assert.deepEqual(first.agent?.steps.map(call => call.id), ["kept"]);

  // The turn stopped: the other agent and its calls did not finish.
  stopTools(steps);
  assert.equal(second.state, "stop");
  assert.equal(second.agent?.steps[0].state, "stop");
});

test("a turn was cut short unless its reply finished", () => {
  // Stopped, failed, or ended any way but done.
  assert.equal(wasCutShort({ stopped: true, failed: false, status: null }), true);
  assert.equal(wasCutShort({ stopped: false, failed: true, status: "failed" }), true);
  assert.equal(wasCutShort({ stopped: false, failed: false, status: "cancelled" }), true);
  assert.equal(wasCutShort({ stopped: false, failed: false, status: "interrupted" }), true);
  assert.equal(wasCutShort({ stopped: false, failed: false, status: "completed" }), false);
  assert.equal(wasCutShort({ stopped: false, failed: false, status: "waiting" }), false);
  assert.equal(wasCutShort({ stopped: false, failed: false, status: null }), false);
});

test("a running turn's line says what holds it up, each from its own start", () => {
  const steps = streamed();
  startTool(steps, tool("b"), 5000);
  let holdups = noHoldups();

  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "working", start: 0, doing: null });

  holdups = heldUp(holdups, { kind: "compacting" }, 6000);
  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "compacting", start: 6000, doing: null });

  // Out of reach shows over summarizing; trying again keeps its start.
  holdups = heldUp(holdups, { kind: "connection", reach: "lost" }, 7000);
  holdups = heldUp(holdups, { kind: "connection", reach: "lost" }, 9000);
  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "unreachable", start: 7000, doing: null });
  assert.deepEqual(liveLine([], holdups, 0, true), { kind: "unsent", start: 7000, doing: null }, "a prompt the server has not taken");

  holdups = heldUp(holdups, { kind: "connection", reach: "back" }, 10000);
  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "compacting", start: 6000, doing: null });

  holdups = heldUp(holdups, { kind: "compacted" }, 11000);
  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "working", start: 0, doing: null });
});

test("agents spawned one after another share a card, and take the model they are said to run on", () => {
  const steps: TurnStep[] = [];
  for (const id of ["a1", "a2"]) startTool(steps, { id, name: "spawn_agent", label: "Agent: Inbox", state: "run", agent: run("Inbox"), args: null, output: null }, 0);
  nameAgent(steps, "a2", "openai/model", "Read the inbox.");
  assert.deepEqual(shown(layout(steps, "running")), ["start: agents a1 a2"]);
  const [first, second] = toolSteps(steps);
  assert.deepEqual([first.agent?.model, second.agent?.model, second.agent?.task], [null, "openai/model", "Read the inbox."]);
  // An older server's record names no model: what was seen live stays.
  endAgent(steps, "a2", run("Inbox"), "ok");
  assert.equal(toolSteps(steps)[1].agent?.model, "openai/model");
});
