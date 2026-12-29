// The cards of a reply's OpenUI blocks as the capsule's rows, which stand for them while live mode is on.
import { createParser } from "@openuidev/react-lang";
import { thingyLibrary, writtenPick } from "../ui/openui-library.tsx";
import type { Row } from "./pill-state.ts";

const parser = createParser(thingyLibrary.toJSONSchema(), thingyLibrary.root);

/// The most rows one reply gives.
const MOST = 8;

/// The rows of the cards in `blocks`, in order.
export function cardRows(blocks: readonly string[]): Row[] {
  return blocks.flatMap(block => [...cardsIn(parser.parse(block).root)]).slice(0, MOST);
}

function* cardsIn(value: unknown): Generator<Row> {
  if (Array.isArray(value)) {
    for (const item of value) yield* cardsIn(item);
    return;
  }

  if (typeof value !== "object" || value === null) return;
  if (!("typeName" in value) || !("props" in value) || typeof value.props !== "object" || value.props === null) return;
  const card = asRow(value.typeName, value.props);

  if (card) yield card;
  else yield* cardsIn(Object.values(value.props));
}

function asRow(type: unknown, props: object): Row | null {
  const written = writtenPick(type, props);
  if (!written) return null;
  const { pick, url } = written;

  return {
    kind: pick.kind === "media" ? "other" : pick.kind,
    title: pick.title,
    subtitle: [pick.subtitle, pick.status?.text ?? null].filter(part => part !== null).join(" \u00b7 ") || null,
    start: null,
    end: null,
    app: null,
    url: pick.opens ?? url,
    image: pick.image,
    people: [],
    facts: [...pick.facts, ...(pick.meta ? [pick.meta] : [])],
  };
}
