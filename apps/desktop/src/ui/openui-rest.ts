// What a card holds at rest: before any query answers and before the reader touches a field. All of
// it is in the card's own text, so an address, a picture or a request that is not among it holds, or
// was picked by, something the card loaded or the reader entered.
import { createParser, evaluate, evaluateRoot, isElementNode, tokenize, type EvaluationContext, type Library, type ParseResult } from "@openuidev/lang-core";
import { requestKey } from "./openui-asks.tsx";
import { mapsUrl, MAP_CREDIT } from "./openui-map.tsx";
import type { Pick } from "./openui-picks.ts";

export interface AtRest {
  /// Whether `address` is fixed in the card's text, of a page or of a picture. Each for itself: a
  /// picture loads with no press.
  fixedPage(address: string): boolean;
  fixedPicture(address: string): boolean;
  /// Whether the card runs a query on anything but prices, so what it shows can tell of the user.
  personal: boolean;
  /// Each request a query makes with the values of the text alone, by its key.
  requests: ReadonlySet<string>;
}

const NOTHING: AtRest = { fixedPage: () => false, fixedPicture: () => false, personal: true, requests: new Set() };

/// One spelling of an address, as the page that opens it reads it.
function spelled(address: string): string {
  try { return new URL(address.trim()).href; } catch { return address; }
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);

/// The components in `value`, with those in them.
function* elementsIn(value: unknown): Generator<{ typeName: string; props: Record<string, unknown> }> {
  if (Array.isArray(value)) { for (const each of value) yield* elementsIn(each); return; }
  if (!isElementNode(value)) return;
  yield value;
  for (const prop of Object.values(value.props)) yield* elementsIn(prop);
}

/// Reads a component as a card of `Cards`; null for any other.
type ReadPick = (typeName: string, props: Record<string, unknown>) => { pick: Pick; url: string } | null;

/// The addresses of the pages that component `typeName` opens.
function pagesOf(typeName: string, props: Record<string, unknown>, readPick: ReadPick): unknown[] {
  switch (typeName) {
    case "Link":
    case "ProductRow": return [props.url];
    case "Button": return stepsOf(props.action).map(step => step.url);
    case "Map": return [MAP_CREDIT, ...pinsOf(props.pins).map(mapsUrl)];
    default: {
      const card = readPick(typeName, props);
      return card ? [card.url, card.pick.opens, card.pick.action?.url] : [];
    }
  }
}

/// The addresses that component `typeName` gets its picture from. A card without one has the server
/// look for it on its page.
function picturesOf(typeName: string, props: Record<string, unknown>, readPick: ReadPick): unknown[] {
  switch (typeName) {
    case "Image": return [props.url];
    case "ProductRow": return [props.image];
    default: {
      const card = readPick(typeName, props);
      return card ? [card.pick.image, card.url] : [];
    }
  }
}

const spelledAll = (addresses: readonly unknown[]) => new Set(addresses.flatMap(address => typeof address === "string" ? [spelled(address)] : []));

/// The steps of a button's action.
export const stepsOf = (action: unknown): Record<string, unknown>[] => isRecord(action) && Array.isArray(action.steps) ? action.steps.filter(isRecord) : [];

const pinsOf = (pins: unknown) => [...elementsIn(pins)].flatMap(({ props: { label, lat, lng } }) => typeof label === "string" && typeof lat === "number" && typeof lng === "number" ? [{ label: label.trim(), lat, lng }] : []);

/// What the card `source` holds at rest, by the runtime's own parser and evaluator.
export function atRest(source: string, library: Library, readPick: ReadPick): AtRest {
  try {
    return restOf(source, library, readPick);
  } catch (error) {
    // A card that cannot be read this way asks for all it does.
    console.warn("reading a card:", error);
    return NOTHING;
  }
}

function restOf(source: string, library: Library, readPick: ReadPick): AtRest {
  const card: ParseResult = createParser(library.toJSONSchema(), library.root).parse(source);
  const defaults = new Map<string, unknown>();
  const text: EvaluationContext = { getState: name => card.stateDeclarations[name] ?? null, resolveRef: name => defaults.get(name) ?? null };
  for (const { statementId, defaultsAST } of card.queryStatements) defaults.set(statementId, defaultsAST ? evaluate(defaultsAST, text) : null);

  const requests = [...card.queryStatements, ...card.mutationStatements].flatMap(({ toolAST, argsAST }) => {
    const tool = toolAST && evaluate(toolAST, text), args = argsAST ? evaluate(argsAST, text) : {};
    return typeof tool === "string" && isRecord(args) ? [requestKey(tool, args)] : [];
  });
  const elements = [...elementsIn(evaluateRoot(card, { ctx: text, library, store: null }))];
  const pages = spelledAll(elements.flatMap(({ typeName, props }) => pagesOf(typeName, props, readPick))), pictures = spelledAll(elements.flatMap(({ typeName, props }) => picturesOf(typeName, props, readPick)));
  // The marks of a stored message could hide a query from this parser.
  const hidden = source.includes("]]>"), tools = [...card.queryStatements, ...card.mutationStatements].map(({ toolAST }) => toolAST);

  // With nothing to load, the reader alone picks what shows, among what the text says.
  if (!hidden && !tools.length) {
    for (const address of spelledAll(tokenize(source).map(({ v }) => v))) { pages.add(address); pictures.add(address); }
  }

  return {
    fixedPage: address => pages.has(spelled(address)),
    fixedPicture: address => pictures.has(spelled(address)),
    personal: hidden || tools.some(tool => tool?.k !== "Str" || tool.v !== "stock_quote"),
    requests: new Set(requests),
  };
}
