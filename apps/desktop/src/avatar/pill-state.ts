// Live mode's two lines, what the user says and what Thingy answers: in the pill the avatar becomes at the top of
// the screen while the bar is hidden, and in the bar's live dock. Both draw them from the native `live` view.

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

/// The user's line before anything is said; the small pill says it listens instead.
const START_HINT = "Start talking…";

/// The longest line shown whole; past it the start goes, since the newest words matter.
const MAX_LINE = 140;

/// The two lines for `view`, with `said`, the last message live mode sent ("" for none).
export function panelLines(view: PanelView, said: string): PanelLines {
  return { mode: modeOf(view), you: you(view, said), thingy: thingy(view) };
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

/// Whether the pill stays small: nothing said yet, nothing from Thingy and no toast, so it only says it listens.
export function compact(lines: PanelLines, toast: string | null): boolean {
  return toast === null && lines.you.kind === "hint" && lines.thingy.kind === "none";
}

/// What the small pill says: that it listens, or the hint when there is more to it, such as holding Option.
export function compactLabel(lines: PanelLines): string {
  if (lines.you.kind !== "hint" || lines.you.text === START_HINT) return "Listening";
  return lines.you.text;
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
