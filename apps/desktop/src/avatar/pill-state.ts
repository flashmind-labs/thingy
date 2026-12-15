// Live mode's dialogue in the pill the avatar becomes at the top of the screen: one line beside the robot, what the
// user says as they say it (words still being heard greyed), then Thingy's reply in its place. Drawn from the
// native `live` view.

/// What live mode is doing, as the native side names it.
export type Phase = "listening" | "holding" | "thinking" | "speaking" | "waiting";

/// What the pill draws from a `view` event.
export interface PanelView {
  phase: Phase;
  /// What the user said so far this turn, settled.
  words: string;
  /// The words after `words` that may still change.
  partial: string;
  /// Thingy's line: its reply as it is written or read out.
  line: string | null;
  /// The step Thingy is on while it acts.
  step: string | null;
  speaking: boolean;
  /// Push to talk: nothing listens between holds.
  hold_only: boolean;
  /// Option came up and the last words are on their way.
  finishing: boolean;
  /// A voice note's title, when one is read out.
  title: string | null;
}

/// The user's line.
export type YouLine =
  /// Nothing said yet: what to do.
  | { kind: "hint"; text: string }
  /// Words being heard: `partial` may still change and shows muted.
  | { kind: "hearing"; words: string; partial: string }
  /// The last thing the user said, sent.
  | { kind: "said"; text: string }
  /// A voice note is only read out.
  | { kind: "none" };

/// Thingy's line.
export type ThingyLine =
  | { kind: "none" }
  | { kind: "thinking" }
  /// A small status while Thingy acts.
  | { kind: "step"; text: string }
  /// The reply; `streaming` while it is still written or read out.
  | { kind: "reply"; text: string; streaming: boolean }
  | { kind: "waiting" };

/// How the pill's dot looks.
export type Mode = "idle" | "listen" | "hold" | "think" | "speak" | "wait";

export interface PanelLines {
  mode: Mode;
  you: YouLine;
  thingy: ThingyLine;
}

const PHASES: readonly Phase[] = ["listening", "holding", "thinking", "speaking", "waiting"];

/// The user's line before anything is said.
const START_HINT = "Listening";

/// The longest line kept; past it the start goes, since the newest words matter. The pill shows the last three
/// lines of it.
const MAX_LINE = 400;

/// The two lines for `view`, with `said`, the last message live mode sent ("" for none).
export function panelLines(view: PanelView, said: string): PanelLines {
  return { mode: modeOf(view), you: you(view, said), thingy: thingy(view) };
}

/// Whether live mode hears the user now: all the time it is on, while Thingy works and speaks too, so they can talk
/// over it. Push to talk hears only while Option is held, and a voice note never.
export function hears(view: PanelView): boolean {
  if (view.title !== null) return false;
  return !view.hold_only || view.phase === "holding";
}

function modeOf(view: PanelView): Mode {
  switch (view.phase) {
    case "holding": return "hold";
    case "waiting": return "wait";
    case "speaking": return "speak";
    case "thinking": return view.speaking ? "speak" : "think";
    case "listening":
      if (view.speaking) return "speak";
      return view.hold_only ? "idle" : "listen";
  }
}

function you(view: PanelView, said: string): YouLine {
  if (view.title !== null) return { kind: "none" };
  // The words still changing carry their own leading space, as they follow the settled ones.
  const words = flat(view.words);
  const partial = (words ? view.partial.replace(/\s+/g, " ") : flat(view.partial)).trimEnd();

  if (words || partial.trim()) {
    // Clipped together, from the start.
    const both = tail(words + partial);
    const cut = Math.max(0, both.length - partial.length);
    return { kind: "hearing", words: both.slice(0, cut), partial: both.slice(cut) };
  }

  if (view.finishing) return { kind: "hint", text: "Sending…" };
  if (flat(said)) return { kind: "said", text: tail(flat(said)) };
  return { kind: "hint", text: view.hold_only && view.phase !== "holding" ? "Hold Option to talk" : START_HINT };
}

function thingy(view: PanelView): ThingyLine {
  const line = view.line ? tail(flat(view.line)) : "";
  const step = view.step ? tail(flat(view.step)) : "";
  if (view.phase === "waiting") return { kind: "waiting" };
  // Reading a reply out, its words show over any step.
  if (step && view.phase !== "speaking") return { kind: "step", text: step };
  if (line) return { kind: "reply", text: line, streaming: view.phase === "thinking" || view.phase === "speaking" };
  if (step) return { kind: "step", text: step };
  return view.phase === "thinking" ? { kind: "thinking" } : { kind: "none" };
}

/// How long a toast stands in for Thingy's line: a failure says why, which takes longer to read.
export function toastMs(bad: boolean): number {
  return bad ? 7000 : 1600;
}

/// A toast standing in for Thingy's line; `bad` when it says why something failed.
export interface PillToast { text: string; bad: boolean }

/// The one line beside the robot in the pill.
export type Bubble =
  /// Nothing said yet: that it listens, or how to talk.
  | { kind: "hint"; text: string }
  /// The user talking: `partial` may still change and shows greyed.
  | { kind: "hearing"; words: string; partial: string }
  /// What the user said, sent; `working` while Thingy has not answered yet.
  | { kind: "said"; text: string; working: boolean }
  /// A small status while Thingy acts.
  | { kind: "step"; text: string }
  /// Thingy's reply in place of what was said; `streaming` while it is still written or read out.
  | { kind: "reply"; text: string; streaming: boolean }
  | { kind: "waiting" }
  | { kind: "toast"; text: string; bad: boolean };

/// What the pill's line says for `lines`: the user's words while they talk, else a toast, else Thingy's reply or
/// what it is doing (`doing`, its goal on the Mac, when it has no step of its own), else what was last said, else
/// that it listens.
export function bubble(lines: PanelLines, toast: PillToast | null, doing: string | null = null): Bubble {
  const { you, thingy } = lines;
  if (you.kind === "hearing") return you;
  if (toast) return { kind: "toast", text: toast.text, bad: toast.bad };

  switch (thingy.kind) {
    case "waiting": return thingy;
    case "step": return thingy;
    case "reply": return thingy;
    case "thinking":
      if (doing) return { kind: "step", text: tail(flat(doing)) };
      return you.kind === "said" ? { kind: "said", text: you.text, working: true } : { kind: "step", text: "Thinking" };
    case "none": break;
  }

  if (you.kind === "said") return { kind: "said", text: you.text, working: false };
  if (you.kind === "hint") return you;
  return { kind: "hint", text: START_HINT };
}

/// `payload` as a `PanelView`, or null when it is not one.
export function readPanelView(payload: unknown): PanelView | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  const phase = PHASES.find(p => p === record.phase);
  if (!phase || typeof record.words !== "string") return null;
  const text = (value: unknown) => typeof value === "string" ? value : null;
  return {
    phase,
    words: record.words,
    partial: text(record.partial) ?? "",
    line: text(record.line),
    step: text(record.step),
    speaking: record.speaking === true,
    hold_only: record.hold_only === true,
    finishing: record.finishing === true,
    title: text(record.title),
  };
}

function flat(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

function tail(text: string, max = MAX_LINE): string {
  return text.length > max ? `…${text.slice(text.length - max + 1).trimStart()}` : text;
}
