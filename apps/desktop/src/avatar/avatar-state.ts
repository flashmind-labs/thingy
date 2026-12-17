// The avatar: Thingy on screen while the rest of it is out of sight. What its face does, the chip beside it, whether it
// is tucked into the screen's edge, what the line by it says while Thingy listens, works and answers, and how an
// approval it shows reads. The native side sends `live` events (`View`) and `desktop-work` while the assistant uses
// the Mac.

import { FRONT, PAUSED_LINE, readPlace, withPlace, type Place } from "../overlay/overlay-state.ts";

/// What live mode is doing, as the native side names it.
export type Phase = "listening" | "holding" | "thinking" | "speaking" | "waiting";

/// What the avatar draws from a `view` event.
export interface View {
  phase: Phase;
  /// Push to talk: nothing listens between holds.
  hold_only: boolean;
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
}

/// The line by the avatar: the words heard, the step Thingy is on, or its reply.
export type Caption =
  | { kind: "words"; text: string }
  | { kind: "step"; text: string }
  | { kind: "reply"; text: string };

const PHASES: readonly Phase[] = ["listening", "holding", "thinking", "speaking", "waiting"];

/// The longest caption shown whole.
const MAX_CAPTION = 160;
/// The longest chip shown whole.
const MAX_CHIP = 48;

/// What the robot's face does: blinks at rest, a voice meter for a mouth while it hears the user or speaks, eyes that
/// scan while it works.
export type Mood = "idle" | "listening" | "working" | "speaking";

/// The robot, or the small tab at the screen's edge it is tucked into.
export type Shape = "robot" | "tab";

/// Which side of the screen the robot is on, and which half; what grows beside it grows the other way (`Corner`).
export interface Corner { side: "left" | "right"; edge: "top" | "bottom" }

/// What the avatar knows: live mode's last view, the assistant's goal on the Mac, whether Hide tucked it away,
/// whether the bar is up (it shows the cards then), whether it is docked at the top of the screen as live mode's
/// pill (which shows what is said and the reply, bar or no bar), and whether a card waits in the avatar.
export interface Scene {
  view: View | null;
  goal: string | null;
  /// Where the assistant works on the Mac.
  place: Place;
  tucked: boolean;
  bar: boolean;
  docked: boolean;
  asking: boolean;
}

/// What the avatar draws for a scene.
export interface Face {
  mood: Mood;
  /// What Thingy is doing, beside the robot.
  chip: string | null;
  shape: Shape;
  /// Captions and cards show only while the bar is not up to show them.
  cards: boolean;
  /// The caption and the toast by the robot show only while nothing else shows live mode's words.
  say: boolean;
  /// Live mode's pill with the dialogue: whenever it is docked in live mode, whether the bar is up or not.
  pill: boolean;
}

/// What the avatar draws for `scene`. Tucked away it stays a tab until something needs it.
export function face(scene: Scene): Face {
  const busy = scene.view !== null || scene.goal !== null || scene.asking;
  return {
    mood: mood(scene),
    chip: scene.bar || scene.docked ? null : chip(scene),
    shape: scene.tucked && !busy ? "tab" : "robot",
    cards: !scene.bar,
    say: !scene.bar && !scene.docked,
    pill: scene.docked && scene.view !== null && scene.view.title === null,
  };
}

function mood({ view, goal }: Scene): Mood {
  if (!view) return goal ? "working" : "idle";

  switch (view.phase) {
    case "holding": return "listening";
    case "speaking": return "speaking";
    case "thinking":
    case "waiting": return view.speaking ? "speaking" : "working";
    case "listening":
      if (view.speaking) return "speaking";
      // Push to talk between holds: nothing listens.
      return view.hold_only ? "idle" : "listening";
  }
}

function chip({ view, goal, place }: Scene): string | null {
  const step = view?.step ? clip(withPlace(view.step, place), MAX_CHIP) : null;
  const doing = goal ? clip(goal === PAUSED_LINE ? goal : withPlace(goal, place), MAX_CHIP) : null;
  if (!view || view.title !== null) return doing;

  switch (view.phase) {
    case "waiting": return "Waiting for you";
    case "thinking": return step ?? doing ?? "Thinking";
    // An early turn may already be at work while the user still talks.
    case "holding":
    case "listening": return step ?? doing;
    case "speaking": return null;
  }
}

/// `payload` as a `Corner`, the bottom right one when it is not one.
export function readCorner(payload: unknown): Corner {
  if (typeof payload !== "object" || payload === null) return { side: "right", edge: "bottom" };
  const record: Record<string, unknown> = { ...payload };
  return { side: record.side === "left" ? "left" : "right", edge: record.edge === "top" ? "top" : "bottom" };
}

/// The goal from a `desktop-work` event: set by `begin`, cleared by `end`, the pause line while the user took over,
/// unchanged by anything else.
export function readWork(payload: unknown, goal: string | null): string | null {
  if (typeof payload !== "object" || payload === null) return goal;
  const record: Record<string, unknown> = { ...payload };
  if (record.kind === "begin") return typeof record.goal === "string" && record.goal.trim() ? record.goal : null;
  if (record.kind === "paused") return PAUSED_LINE;
  if (record.kind === "end") return null;
  return goal;
}

/// Where the work is from a `desktop-work` event: set by `place`, in front again after `end`, unchanged by anything else.
export function readWorkPlace(payload: unknown, place: Place): Place {
  if (typeof payload !== "object" || payload === null) return place;
  const record: Record<string, unknown> = { ...payload };
  if (record.kind === "end") return FRONT;
  if (record.kind !== "place") return place;
  return readPlace(record.place) ?? place;
}

/// `payload` as a `View`, or null when it is not one.
export function readView(payload: unknown): View | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  const phase = PHASES.find(p => p === record.phase);
  if (!phase || typeof record.words !== "string") return null;
  const text = (value: unknown) => typeof value === "string" ? value : null;
  return {
    phase,
    hold_only: record.hold_only === true,
    words: record.words,
    line: text(record.line),
    step: text(record.step),
    speaking: record.speaking === true,
    title: text(record.title),
    finishing: record.finishing === true,
  };
}

/// What the line by the avatar says for `view`, or null for nothing.
export function caption(view: View): Caption | null {
  if (view.title !== null) return null;
  const words = clip(view.words);

  switch (view.phase) {
    case "holding":
    case "listening":
    case "waiting":
      // An early turn may already be at work while the user still talks.
      if (words) return { kind: "words", text: words };
      if (view.step) return { kind: "step", text: clip(view.step) };
      // The last reply stays by the avatar until the next message (or it hides).
      return view.line ? { kind: "reply", text: clip(view.line) } : null;
    case "thinking":
      if (view.step) return { kind: "step", text: clip(view.step) };
      return view.line ? { kind: "reply", text: clip(view.line) } : null;
    case "speaking":
      if (view.line) return { kind: "reply", text: clip(view.line) };
      return view.step ? { kind: "step", text: clip(view.step) } : null;
  }
}

/// How long a finished reply stays by the avatar.
export const REPLY_SHOWN_MS = 8000;

/// Whether the reply by the avatar is finished, so it can hide after a while: live mode listens again.
export function replyDone(view: View): boolean {
  return view.phase === "listening" || view.phase === "holding" || view.phase === "waiting";
}

/// An action waiting for the user's OK.
export interface Approval { query_id: string; app: string; action: string; fields: { label: string; value: string }[] }

/// How the avatar's card asks: its title and the fields under it.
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

function clip(text: string, max = MAX_CAPTION): string {
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}
