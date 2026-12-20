// An approval card's "All parameters": every argument of the call, as the
// server sends it (JSON with secrets masked), read into a tree to show.

/// What the server puts in place of a secret value.
export const MASKED = "••••••";

/// Lists longer than this start folded, with their length as the summary.
export const OPEN_LIST_MAX = 5;

/// One value of the call's arguments.
export type Param =
  | { kind: "text"; text: string }
  | { kind: "masked" }
  | { kind: "literal"; text: string }
  | { kind: "list"; items: readonly Param[] }
  | { kind: "map"; entries: readonly ParamEntry[] };

/// A named value: an object's key, or a list item's place from 1.
export interface ParamEntry { key: string; value: Param }

/// The rows the section lists at its top: each argument of one call, or
/// "Call 1", "Call 2" for a card over several. `null` when there is nothing
/// to show, such as a card from a server before it.
export function parseArguments(json: unknown): readonly ParamEntry[] | null {
  if (typeof json !== "string" || json.trim() === "") return null;

  let value: unknown;
  try {
    value = JSON.parse(json);
  } catch {
    return [{ key: "Arguments", value: { kind: "text", text: json } }];
  }

  const param = toParam(value);
  switch (param.kind) {
    case "map":
      return param.entries.length > 0 ? param.entries : null;
    case "list":
      return param.items.length > 0 ? param.items.map((item, i) => ({ key: `Call ${i + 1}`, value: item })) : null;
    default:
      return [{ key: "Arguments", value: param }];
  }
}

/// `value` from `JSON.parse` as a tree, keeping its keys in their order.
export function toParam(value: unknown): Param {
  if (typeof value === "string") return value === MASKED ? { kind: "masked" } : { kind: "text", text: value };
  if (value === null || typeof value === "number" || typeof value === "boolean") return { kind: "literal", text: String(value) };
  if (Array.isArray(value)) return { kind: "list", items: value.map(toParam) };
  if (typeof value === "object") return { kind: "map", entries: Object.entries(value).map(([key, item]) => ({ key, value: toParam(item) })) };
  return { kind: "literal", text: String(value) };
}

/// A list's or object's items as entries: a list's numbered from 1.
export function children(param: Param & { kind: "list" | "map" }): readonly ParamEntry[] {
  return param.kind === "map" ? param.entries : param.items.map((value, i) => ({ key: String(i + 1), value }));
}

/// What a folded list or object says of itself, such as "12 items".
export function countLabel(param: Param & { kind: "list" | "map" }): string {
  const n = param.kind === "map" ? param.entries.length : param.items.length;
  const noun = param.kind === "map" ? "field" : "item";
  return `${n} ${noun}${n === 1 ? "" : "s"}`;
}

/// Whether a list or object starts folded.
export const startsFolded = (param: Param & { kind: "list" | "map" }) => param.kind === "list" && param.items.length > OPEN_LIST_MAX;
