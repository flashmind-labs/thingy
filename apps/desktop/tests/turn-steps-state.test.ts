import test from "node:test";
import assert from "node:assert/strict";
import { endAgent, endTool, foldsWhenDone, heldUp, layout, liveLine, mergeSteps, noHoldups, progressSummary, replyHtml, savedSteps, startAgentCall, startTool, stopTools, think, thinkingNow, toolSteps, write, type TurnBlock, type TurnStep } from "../src/chat/turn-steps-state.ts";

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
    case "tools": return `tools ${row.steps.map(step => step.id).join(" ")}`;
  }
}).join(", ")}`);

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
    "after:text:0 [Thought for 1s · Used 1 tool, open]: tool a, thinking Check again.",
    "text <p>Second pass done.</p>",
  ]);
});

test("a folded finished turn shows its texts, each run of steps under its line", () => {
  assert.deepEqual(shown(layout(streamed(), false, false)), [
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
  assert.deepEqual(shown(layout(steps, false, false)), [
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
  assert.deepEqual(shown(layout(steps, true, false)), ["start [Thought for 3s · Used 3 tools (1 failed)]: tool c"]);
  assert.deepEqual(toolSteps(steps).map(step => step.state), ["ok", "bad", "run"]);
  // Opened by the reader, it shows every step where it ran, and stays open.
  assert.deepEqual(shown(layout(steps, true, false, new Set(["start"]))), [`start [Thought for 3s · Used 3 tools (1 failed), open]: ${every}`]);

  write(steps, 0, "<p>Done.</p>", 6000);
  assert.deepEqual(shown(layout(steps, true, false)), ["start [Thought for 3s · Used 3 tools (1 failed)]: tool c", "text <p>Done.</p>"]);
  assert.deepEqual(shown(layout(steps, false, false)), ["start [Thought for 3s · Used 3 tools (1 failed)]: ", "text <p>Done.</p>"]);
  // A turn cut short starts with every step open, under the line that folds them.
  assert.deepEqual(shown(layout(steps, false, true)), [`start [Thought for 3s · Used 3 tools (1 failed), open]: ${every}`, "text <p>Done.</p>"]);
  assert.deepEqual(shown(layout(steps, false, true, new Set(["start"]))), ["start [Thought for 3s · Used 3 tools (1 failed)]: ", "text <p>Done.</p>"]);
});

test("a running turn shows the calls before and after its texts", () => {
  const steps = streamed().slice(0, 3);
  startTool(steps, tool("b"), 2500);
  startTool(steps, { ...tool("c"), name: "read_mail", label: "Read mail" }, 2600);
  assert.deepEqual(shown(layout(steps, true, true)), ["start: thinking First look.", "text <p>Progress so far.</p>", "after:text:0 [Used 3 tools, open]: tools a b, tool c"]);
  assert.deepEqual(shown(layout(steps, true, false)), ["start: thinking First look.", "text <p>Progress so far.</p>", "after:text:0 [Used 3 tools]: tool c"]);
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
  ], (call: { name: string; success: boolean }) => call.name === "suggest_replies" ? null : { id: "", name: call.name, label: call.name, state: call.success ? "ok" : "bad", agent: null, args: null, output: null });
  assert.deepEqual(steps, [
    { kind: "thinking", thought: { text: "First look.\n\nMore.", start: 0, ms: null, touched: false, open: false, ended: false } },
    { kind: "text", segment: null, html: "<p>Progress so far.</p>" },
    { kind: "tool", step: { id: "", name: "search_mail", label: "search_mail", state: "bad", agent: null, args: null, output: null } },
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

  const box = layout(steps, true, true)[0];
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

test("calls that read differently keep their own rows", () => {
  const steps: TurnStep[] = [];
  startTool(steps, { id: "a", name: "attach", label: "Reading lease.pdf", state: "run", agent: null, args: null, output: null }, 0);
  startTool(steps, { id: "b", name: "attach", label: "Reading notes.txt", state: "run", agent: null, args: null, output: null }, 1);
  assert.deepEqual(shown(layout(steps, true, true)), ["start [Read 2 files, open]: tool a, tool b"]);
});

test("an agent's calls go inside its step, which keeps its own row and ends with its report", () => {
  const steps: TurnStep[] = [];
  const agent = (id: string, task: string) => ({ id, name: "spawn_agent", label: `Agent: ${task}`, state: "run" as const, agent: { task, summary: null, steps: [] }, args: null, output: null });
  startTool(steps, agent("a1", "Inbox"), 0);
  startTool(steps, agent("a2", "Inbox"), 1);
  startAgentCall(steps, "a1", tool("a1::c1"), 2);
  startAgentCall(steps, "a2", tool("a2::c1"), 3);
  startAgentCall(steps, "gone", tool("gone::c1"), 4);

  // Two agents on the same task still draw a row each, and a call of an
  // agent not shown goes after the turn's steps.
  assert.deepEqual(shown(layout(steps, true, false)), ["start: tool a1, tool a2, tool gone::c1"]);
  const [first, second] = toolSteps(steps);
  assert.deepEqual(first.agent?.steps.map(call => call.id), ["a1::c1"]);
  assert.deepEqual(second.agent?.steps.map(call => call.id), ["a2::c1"]);

  endTool(steps, "a1::c1", true, "");
  assert.equal(first.agent?.steps[0].state, "ok");
  endAgent(steps, "a1", { task: "Inbox", summary: "Moved 3.", steps: [tool("kept")] }, "ok");
  assert.equal(first.state, "ok");
  assert.equal(first.agent?.summary, "Moved 3.");
  assert.deepEqual(first.agent?.steps.map(call => call.id), ["kept"]);

  // The turn stopped: the other agent and its calls did not finish.
  stopTools(steps);
  assert.equal(second.state, "stop");
  assert.equal(second.agent?.steps[0].state, "stop");
});

test("a turn cut short keeps its steps open as they showed", () => {
  // Stopped, failed, or ended any way but done: what showed stays.
  assert.equal(foldsWhenDone({ stopped: true, failed: false, status: null }), false);
  assert.equal(foldsWhenDone({ stopped: false, failed: true, status: "failed" }), false);
  assert.equal(foldsWhenDone({ stopped: false, failed: false, status: "cancelled" }), false);
  assert.equal(foldsWhenDone({ stopped: false, failed: false, status: "interrupted" }), false);
  // A finished reply folds its steps under the heading.
  assert.equal(foldsWhenDone({ stopped: false, failed: false, status: "completed" }), true);
  assert.equal(foldsWhenDone({ stopped: false, failed: false, status: "waiting" }), true);
  assert.equal(foldsWhenDone({ stopped: false, failed: false, status: null }), true);
});

test("a stopped turn's steps show when it is done", () => {
  const steps = streamed();
  startTool(steps, tool("b"), 5000);
  stopTools(steps);
  const open = layout(steps, false, !foldsWhenDone({ stopped: true, failed: false, status: null }));
  const rows = open.flatMap(block => block.kind === "work" ? block.rows : []);
  assert.deepEqual(rows.map(row => row.kind), ["thinking", "tool", "thinking", "tool"]);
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

  holdups = heldUp(holdups, { kind: "connection", reach: "back" }, 10000);
  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "compacting", start: 6000, doing: null });

  holdups = heldUp(holdups, { kind: "compacted" }, 11000);
  assert.deepEqual(liveLine(steps, holdups, 0), { kind: "working", start: 0, doing: null });
});

test("anything the model or a tool does ends every holdup", () => {
  let holdups = heldUp(noHoldups(), { kind: "compacting" }, 1);
  holdups = heldUp(holdups, { kind: "connection", reach: "lost" }, 2);

  assert.deepEqual(heldUp(holdups, { kind: "progress" }, 3), noHoldups());
});

test("text written last hides the line, unless the turn is held up", () => {
  const steps: TurnStep[] = [];
  write(steps, 0, "<p>Here it is</p>", 0);

  assert.equal(liveLine(steps, noHoldups(), 0), null);
  assert.deepEqual(liveLine(steps, heldUp(noHoldups(), { kind: "connection", reach: "lost" }, 5), 0), { kind: "unreachable", start: 5, doing: null });
});

test("a turn that has done nothing yet thinks", () => {
  assert.deepEqual(liveLine([], noHoldups(), 42), { kind: "thinking", start: 42, doing: null });
});

test("the line says what the thought being written says now", () => {
  const steps: TurnStep[] = [];
  think(steps, "Plain start\nmore", 0);
  assert.equal(thinkingNow(steps), "Plain start");
  steps.length = 0;
  think(steps, "**Reading the inbox**\n\nThere are", 0);
  assert.deepEqual(liveLine(steps, noHoldups(), 0), { kind: "thinking", start: 0, doing: "Reading the inbox" });

  // A new heading is what it thinks now.
  think(steps, " three.\n\n## Sorting receipts\nSome are old.", 10);
  assert.equal(thinkingNow(steps), "Sorting receipts");
  // Folded, the thought is hidden under a line that opens to it.
  assert.deepEqual(shown(layout(steps, true, false)), ["start [Thinking]: "]);
  assert.deepEqual(shown(layout(steps, true, false, new Set(["start"]))), ["start [Thinking, open]: thinking **Reading the inbox**\n\nThere are three.\n\n## Sorting receipts\nSome are old."]);

  // Once a call starts, the thought ended: nothing to say.
  startTool(steps, tool("a"), 20);
  assert.equal(thinkingNow(steps), null);
  assert.deepEqual(liveLine(steps, noHoldups(), 0), { kind: "working", start: 0, doing: null });
});

test("a box's line names at most two kinds of call and counts the rest", () => {
  const call = (name: string, state: "ok" | "bad" = "ok"): TurnStep => ({ kind: "tool", step: { ...tool(name), name, state } });
  const thought = (ms: number | null): TurnStep => ({ kind: "thinking", thought: { text: "", start: 0, ms, touched: false, open: false, ended: true } });
  assert.equal(progressSummary([thought(21000), ...Array.from({ length: 8 }, () => call("exec")), call("memory"), call("memory", "bad")]),
    "Thought for 21s · Ran 8 commands, used 2 other tools (1 failed)");
  assert.equal(progressSummary([call("web_search"), call("attach"), call("GMAIL_FETCH"), call("memory", "bad")]),
    "Made 1 web request, read 1 file, performed 2 other actions (1 failed)");
  // A saved thought's length is not known.
  assert.equal(progressSummary([thought(null), call("memory")]), "Thought · Used 1 tool");
  assert.equal(progressSummary([thought(400)]), "Thought for 1s");
  assert.equal(progressSummary([call("run_command"), call("command_session"), call("web_scrape"), call("read_file")]),
    "Ran 2 commands, made 1 web request, performed 1 other action");
});
