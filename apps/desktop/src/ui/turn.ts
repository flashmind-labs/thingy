// The shapes of a chat turn that the bar, the window and the agent views draw.
import type { AnsweredChoice } from "../chat/choice-cards-state.ts";

/// A tool step of a turn, as the chat shows it. A step still running when
/// its turn ends is marked stopped.
export interface Step {
  id: string;
  /// The tool's name, for its row's icon.
  name: string;
  label: string;
  state: "run" | "ok" | "bad" | "stop";
  /// The agent a `spawn_agent` call runs, or `null` for any other call.
  agent: AgentRun | null;
  /// What it was called with, as JSON with secrets blanked; `null` until
  /// the server lists it, or when it kept none.
  args: string | null;
  output: StepOutput;
  /// The question an `ask_user` call asked, once answered.
  choice: AnsweredChoice | null;
}

/// What a call returned, with secrets blanked and cut short: nothing while it
/// runs or when none was kept, its text, or the `message` to load it by.
export type StepOutput =
  | { kind: "none" }
  | { kind: "text"; text: string }
  | { kind: "unloaded"; message: number };

/// An agent a turn spawned: its task, its own calls and, once it ended, its
/// report or why it ended without one.
export interface AgentRun {
  /// A few words that name the task.
  title: string;
  task: string;
  /// The model that runs it, `null` when the server did not say.
  model: string | null;
  /// How long it ran, `null` while it runs or when not known.
  ms: number | null;
  /// When it was seen to start, `null` for one read back.
  began: number | null;
  summary: string | null;
  steps: Step[];
  /// How many earlier calls the server did not keep in `steps`.
  dropped: number;
}

/// A thought of the model in a turn: its text so far, when it started and,
/// once something else came, how long it took (`null` while it goes on, or
/// when a saved turn did not keep it). `touched` and `open` keep the
/// reader's choice of folding it; `ended` that it folded once already.
export interface TurnThought {
  text: string;
  /// When it began, `null` for a saved one, whose length is then not known.
  start: number | null;
  ms: number | null;
  touched: boolean;
  open: boolean;
  ended: boolean;
}

/// A chat's scrolling body, which knows whether it follows the newest turn.
export interface ChatBody extends HTMLElement {
  stuck?: boolean;
  /// When the reader last turned the wheel over it, by `performance.now()`.
  wheel?: number;
  /// A finger is still controlling the scroll.
  touching?: boolean;
  /// Where the reader last left it, kept while it is out of the page.
  top?: number;
}
