// What a tool step's details show: the arguments it was called with, one
// line each, and what it returned, pretty when it is JSON. Both are cut so
// a long result never fills the chat.
import { argumentObject, cut } from "./tools.ts";

/// The most of one argument's value a line shows.
export const VALUE_MAX = 300;
/// How much of the output shows at first, and after "Show more".
export const OUTPUT_FIRST = 1500;
export const OUTPUT_MORE = 8000;

/// One argument of a call, its value as text.
export interface ArgumentLine { key: string; value: string }

/// What the details show of a call's arguments: a line each, the text as
/// it came when it is not an object, `empty` for a call without any, or
/// `none` when they are not known.
export type ArgumentsView =
  | { kind: "lines"; lines: ArgumentLine[] }
  | { kind: "text"; text: string }
  | { kind: "empty" }
  | { kind: "none" };

export function argumentsView(args: string | null): ArgumentsView {
  if (!args?.trim()) return { kind: "none" };
  const fields = argumentObject(args);
  if (!fields) return { kind: "text", text: cut(args, VALUE_MAX * 4) };

  const lines = Object.entries(fields).map(([key, value]) => ({ key, value: cut(valueText(value), VALUE_MAX) }));
  return lines.length ? { kind: "lines", lines } : { kind: "empty" };
}

/// An argument's value: text as it is, anything else as compact JSON.
function valueText(value: unknown): string {
  if (typeof value === "string") return value.replace(/\s+/g, " ");
  return JSON.stringify(value) ?? String(value);
}

/// A call's output as the details show it: JSON pretty, cut to `limit`
/// characters. `more` says how much was left out.
export interface OutputView { text: string; more: number }

export function outputView(output: string, limit: number): OutputView {
  const text = prettyOutput(output);
  const chars = Array.from(text);
  if (chars.length <= limit) return { text, more: 0 };
  return { text: chars.slice(0, limit).join(""), more: chars.length - limit };
}

/// `output` indented when it is JSON, else as it came.
export function prettyOutput(output: string): string {
  const trimmed = output.trim();
  if (!/^[[{]/.test(trimmed)) return output;

  try {
    return JSON.stringify(JSON.parse(trimmed), null, 2);
  } catch {
    return output;
  }
}
