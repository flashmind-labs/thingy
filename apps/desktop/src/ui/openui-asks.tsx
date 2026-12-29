// What a card in a shared chat may read. The assistant writes the card and can have read another
// person's text, so none of its queries runs by itself: a button on the card says what each uses
// and where it goes, and a yes is for exactly those tools and arguments.
import { useLayoutEffect, useRef, useState } from "react";
import { pressed, settle } from "../share/steady.ts";
import { toolLabel } from "../chat/tools.ts";

/// A query the card wants to run, waiting for a yes.
interface Ask { key: string; tool: string; args: Args; run(): void }
type Args = Record<string, unknown>;
export interface ToolRequest { name: string; arguments?: Args }

/// A query as it goes out, so a yes for one is none for another.
const keyOf = (tool: string, args: Args) => JSON.stringify([tool, args]);

export interface Asks { list: readonly Ask[]; allow(asks: readonly Ask[]): void }

/// `call` for the card of `source`, which waits for a yes first when `held`, and the questions that wait.
export function useAskedCalls<T>(source: string, held: boolean, call: (request: ToolRequest) => Promise<T>): { callTool(request: ToolRequest): Promise<T>; asks: Asks } {
  const [list, setList] = useState<readonly Ask[]>([]);
  // A card that changed is another card: nothing said to the last one counts.
  const allowed = useRef({ source, keys: new Set<string>() });
  if (allowed.current.source !== source) allowed.current = { source, keys: new Set() };

  return {
    callTool: request => {
      const tool = request.name, args = request.arguments ?? {}, key = keyOf(tool, args);
      if (!held || allowed.current.keys.has(key)) return call(request);
      return new Promise((resolve, reject) => {
        const run = () => { call(request).then(resolve, reject); };
        setList(asks => [...asks, { key, tool, args, run }]);
      });
    },
    asks: {
      list,
      allow: asks => {
        const keys = new Set(asks.map(ask => ask.key));
        for (const key of keys) allowed.current.keys.add(key);
        setList(waiting => waiting.filter(ask => !keys.has(ask.key)));
        for (const ask of list) if (keys.has(ask.key)) ask.run();
      },
    },
  };
}

/// The address a `fetch_json` query reads, `null` when it is none.
function addressOf({ tool, args }: Ask): URL | null {
  if (tool.trim() !== "fetch_json" || typeof args.url !== "string") return null;
  try { return new URL(args.url.trim()); } catch { return null; }
}

/// What a query does and whom it reaches, in words.
function use(ask: Ask): string {
  const tool = ask.tool.trim();
  switch (tool) {
    case "fetch_json": {
      const host = addressOf(ask)?.host;
      return host ? `get data from ${host}` : "get data from an address that cannot be read";
    }
    case "stock_quote": return `look up the price of ${plain(ask.args.symbol)} at Yahoo Finance`;
    case "list_routines": return "read your routines";
    case "list_places": return "read your saved places";
    default: return /^[\w-]+$/.test(tool) ? `use ${connected(tool)}` : `use the tool ${plain(tool)}`;
  }
}

/// A connected app's tool, named by its app as `GMAIL_FETCH_EMAILS`, or by its server as `MCP_NOTES_SEARCH`.
function connected(tool: string): string {
  const server = /^mcp_([a-z0-9-]+)_(.+)$/i.exec(tool);
  return server ? `the MCP server ${server[1].toLowerCase()}: ${server[2].toLowerCase().replaceAll("_", " ")}` : toolLabel(tool);
}

/// `value` as it goes out, with each character that hides or turns text written out.
const plain = (value: unknown) => (typeof value === "string" ? value : JSON.stringify(value) ?? "nothing").replace(/[\p{C}\p{Zl}\p{Zp}\u{34f}\u{115f}\u{1160}\u{17b4}\u{17b5}\u{2800}\u{3164}\u{ffa0}\u{fe00}-\u{fe0f}]/gu, char => `<U+${char.codePointAt(0)?.toString(16).toUpperCase().padStart(4, "0")}>`);

/// The questions of a card, over it. `current` holds what the card's queries ask for now, so one
/// that the card gave up, as when the reader picked another value, does not stay.
export function AskToLoad({ asks, current }: { asks: Asks; current: readonly { tool: string; args: Args }[] }) {
  const wanted = new Set(current.map(({ tool, args }) => keyOf(tool, args))), once = useRef(new Set<string>());
  for (const key of wanted) once.current.add(key);
  const waiting = asks.list.filter((ask, index) => (wanted.has(ask.key) || !once.current.has(ask.key)) && asks.list.findIndex(each => each.key === ask.key) === index);

  // Another question takes no press that was meant for the last one, and the card moves with it.
  const box = useRef<HTMLDivElement>(null), shown = waiting.map(ask => ask.key).join("\n");
  useLayoutEffect(() => { const card = box.current?.closest<HTMLElement>(".oui-block"); if (card) settle(card); }, [shown]);
  if (!waiting.length) return null;

  return <div className="oui-asks" role="group" aria-label="This card wants to load data" ref={box}>
    <b>This card wants to load data</b>
    <ul>{waiting.map(ask => <li key={ask.key}>{addressOf(ask) ? <>Address: <code>{plain(ask.args.url)}</code></> : <code>{plain(ask.tool)} {plain(JSON.stringify(ask.args))}</code>}</li>)}</ul>
    <p>Whoever gets a request reads all of it. While the card is open, it can repeat the same request.</p>
    <button type="button" className="dbtn" onClick={pressed(() => asks.allow(waiting))}>Load: {[...new Set(waiting.map(use))].join(", ")}</button>
  </div>;
}
