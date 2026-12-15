// The orb as voice drive's companion: what the line under it says while Thingy listens, works and
// answers, and how an approval it shows reads. The native side sends `live` events (`View`).

/// What live mode is doing, as the native side names it.
export type Phase = "listening" | "holding" | "thinking" | "speaking" | "waiting";

/// What the orb draws from a `view` event.
export interface View {
  phase: Phase;
  /// What the user said so far this turn.
  words: string;
  /// Thingy's sentence on screen.
  line: string | null;
  /// The tool step running.
  step: string | null;
  speaking: boolean;
  /// A voice note's title, when one is read out.
  title: string | null;
  finishing: boolean;
  /// Started from the drive key: the orb sits beside the pointer.
  drive: boolean;
}

/// The line under the orb: the words heard, the step Thingy is on, or its reply.
export type Caption =
  | { kind: "words"; text: string }
  | { kind: "step"; text: string }
  | { kind: "reply"; text: string };

const PHASES: readonly Phase[] = ["listening", "holding", "thinking", "speaking", "waiting"];

/// The longest caption shown whole.
const MAX_CAPTION = 160;

/// `payload` as a `View`, or null when it is not one.
export function readView(payload: unknown): View | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  const phase = PHASES.find(p => p === record.phase);
  if (!phase || typeof record.words !== "string") return null;
  const text = (value: unknown) => typeof value === "string" ? value : null;
  return {
    phase,
    words: record.words,
    line: text(record.line),
    step: text(record.step),
    speaking: record.speaking === true,
    title: text(record.title),
    finishing: record.finishing === true,
    drive: record.drive === true,
  };
}

/// What the line under the orb says for `view`, or null for nothing.
export function caption(view: View): Caption | null {
  if (view.title !== null) return null;
  const words = clip(view.words);

  switch (view.phase) {
    case "holding":
    case "listening":
    case "waiting":
      // An early turn may already be at work while the user still talks.
      if (words) return { kind: "words", text: words };
      return view.step ? { kind: "step", text: clip(view.step) } : null;
    case "thinking":
      if (view.step) return { kind: "step", text: clip(view.step) };
      return view.line ? { kind: "reply", text: clip(view.line) } : null;
    case "speaking":
      if (view.line) return { kind: "reply", text: clip(view.line) };
      return view.step ? { kind: "step", text: clip(view.step) } : null;
  }
}

/// An action waiting for the user's OK.
export interface Approval { query_id: string; app: string; action: string; fields: { label: string; value: string }[] }

/// How the orb's card asks: its title and the fields under it.
export interface Asked { title: string; fields: { label: string; value: string }[] }

/// The app and action of the Mac's one approval per turn (`mac::APP_NAME`, `mac::ACTION`).
const MAC_APP = "Mac";
const MAC_FOR = "For";

/// The card for `approval`. The Mac asks "Use your Mac for: <goal>?", its goal out of the fields.
export function asked(approval: Approval): Asked {
  if (approval.app === MAC_APP) {
    const goal = approval.fields.find(f => f.label === MAC_FOR)?.value.trim() ?? "";
    return {
      title: goal ? `Use your Mac for: ${clip(goal)}?` : "Use your Mac?",
      fields: approval.fields.filter(f => f.label !== MAC_FOR),
    };
  }
  return { title: `${capital(approval.action)}?`, fields: approval.fields };
}

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function clip(text: string): string {
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > MAX_CAPTION ? `${line.slice(0, MAX_CAPTION - 1).trimEnd()}…` : line;
}
