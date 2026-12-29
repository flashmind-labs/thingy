// What a card may do. The assistant writes the card and can have read text that someone else wrote,
// such as a mail or a web page. So nothing that can carry data out goes by itself, nor behind a
// label the card chose: the card first shows the whole request, page or message, and a button in the
// app's own words says whom it reaches. Where another person's text is sure to be, all of it asks.
import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex, utf8ToBytes } from "@noble/hashes/utils.js";
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Folded } from "../share/folded.tsx";
import type { CardPictures } from "../share/held-picture-view.tsx";
import { webUrl } from "../share/held-picture.ts";
import { bringIntoView, pressed, pressedInView } from "../share/steady.ts";
import { toolLabel } from "../chat/tools.ts";
import type { AtRest } from "./openui-rest.ts";

type Args = Record<string, unknown>;
export interface ToolRequest { name: string; arguments?: Args }
/// A query the card wants to run, waiting for a yes. `card` counts the card's versions.
interface Ask { key: string; card: number; tool: string; args: Args; run(): void }

/// A query as it goes out, so a yes for one is none for another.
export const requestKey = (tool: string, args: Args) => JSON.stringify([tool, args]);

/// Queries that read the user's own places and routines, or a price. The server takes no words with
/// them but a stock symbol.
const OWN_READS = new Set(["list_places", "list_routines", "stock_quote"]);

/// The server trims a tool's name in its own way, so one with more than these could run as another
/// tool than it says.
const PLAIN_NAME = /^[A-Za-z0-9_.-]+$/;

/// Whether a request waits for a yes in an ordinary chat or a dashboard: all do, but reads that can
/// carry nothing out and a connected tool's request that stands in the card's own text, as `rest` has it.
export const asksFirst = ({ name, arguments: args = {} }: ToolRequest, rest: AtRest) =>
  !OWN_READS.has(name) && (name === "fetch_json" || !PLAIN_NAME.test(name) || !rest.requests.has(requestKey(name, args)));

/// Yeses kept beyond this drawing of the card, each for one request or by a `pictureKey`.
export interface KeptYes { has(yes: string): boolean; add(yeses: Iterable<string>): void }

export interface Asks { list: readonly Ask[]; allow(asks: readonly Ask[]): void }

/// `call` for version `card` of a card, which waits for a yes first when it `asks`, and the questions
/// that wait. A card that changed is another card: neither a yes nor a question of the last one counts,
/// but for what is `kept`.
export function useAskedCalls<T>(card: number, asks: (request: ToolRequest) => boolean, call: (request: ToolRequest) => Promise<T>, kept: KeptYes | null): { callTool(request: ToolRequest): Promise<T>; asks: Asks } {
  const [list, setList] = useState<readonly Ask[]>([]);
  const allowed = useRef({ card, keys: new Set<string>() });
  if (allowed.current.card !== card) allowed.current = { card, keys: new Set() };
  const mine = list.filter(ask => ask.card === card);

  return {
    callTool: request => {
      const tool = request.name, args = request.arguments ?? {}, key = requestKey(tool, args);
      if (!asks(request) || allowed.current.keys.has(key) || kept?.has(key)) return call(request);
      return new Promise((resolve, reject) => {
        const run = () => { call(request).then(resolve, reject); };
        setList(asks => [...asks.filter(ask => ask.card === card), { key, card, tool, args, run }]);
      });
    },
    asks: {
      list: mine,
      allow: asks => {
        const keys = new Set(asks.map(ask => ask.key));
        for (const key of keys) allowed.current.keys.add(key);
        kept?.add(keys);
        setList(waiting => waiting.filter(ask => !keys.has(ask.key)));
        for (const ask of mine) if (keys.has(ask.key)) ask.run();
      },
    },
  };
}

// ---------- Pictures ----------

/// The pictures of a card that wait, by host: how many have a fixed address, and the addresses that
/// hold what the card loaded or the reader entered, or that it picked.
export interface PictureAsk { host: string; fixed: number; holding: readonly string[] }
export interface PictureAsks { list: readonly PictureAsk[]; allow(asks: readonly PictureAsk[]): void }

/// What a yes for pictures covers: those of a host whose address is fixed, or one address that holds data.
type PictureYes = { kind: "fixed"; host: string } | { kind: "holding"; address: string };

/// A yes for pictures of the card `source`. It is a digest, as an address can hold the user's data
/// and a dashboard keeps its yeses on the device.
function pictureKey(source: string, yes: PictureYes): string {
  const text = JSON.stringify([source, yes.kind, yes.kind === "fixed" ? yes.host : yes.address]);
  return `picture:${bytesToHex(sha256(utf8ToBytes(text)))}`;
}

/// How version `card` of a card, written as `source`, treats its pictures, and those that wait. In a
/// card that runs a query on the user's data none loads by itself: which ones it draws, and when, can
/// tell of that data. Until a card is whole, nobody knows whether it runs one.
export function usePictureAsks(card: number, source: string, rest: AtRest | null, streaming: boolean, kept: KeptYes | null): { pictures: CardPictures; asks: PictureAsks } {
  const [wanted, setWanted] = useState<readonly { address: string }[]>([]);
  const [allowed, setAllowed] = useState<{ card: number; keys: ReadonlySet<string> }>({ card, keys: new Set() });
  const yes = allowed.card === card ? allowed.keys : null;

  const want = useCallback((address: string) => {
    const one = { address };
    setWanted(all => [...all, one]);
    return () => setWanted(all => all.filter(each => each !== one));
  }, []);
  const pictures = useMemo<CardPictures>(() => {
    const has = (of: PictureYes) => { const key = pictureKey(source, of); return yes?.has(key) || kept?.has(key) || false; };

    return {
      want,
      leave: address => {
        const holding = !rest?.fixedPicture(address), host = webUrl(address)?.host;
        if (streaming) return "card's question";
        if (rest && !rest.personal) return holding ? "own press" : "loads";
        return host !== undefined && has(holding ? { kind: "holding", address } : { kind: "fixed", host }) ? "loads" : "card's question";
      },
    };
  }, [source, rest, streaming, yes, kept, want]);

  const hosts = new Map<string, { fixed: Set<string>; holding: Set<string> }>();
  for (const { address } of streaming ? [] : wanted) {
    const host = webUrl(address)?.host;
    if (host === undefined || pictures.leave(address) !== "card's question") continue;
    const of = hosts.get(host) ?? { fixed: new Set(), holding: new Set() };
    hosts.set(host, of);
    (rest?.fixedPicture(address) ? of.fixed : of.holding).add(address);
  }

  return {
    pictures,
    asks: {
      list: [...hosts].map(([host, { fixed, holding }]) => ({ host, fixed: fixed.size, holding: [...holding] })),
      allow: asks => {
        // For what the question showed, and nothing else.
        const keys = asks.flatMap(({ host, fixed, holding }) => [
          ...fixed ? [pictureKey(source, { kind: "fixed", host })] : [],
          ...holding.map(address => pictureKey(source, { kind: "holding", address })),
        ]);
        kept?.add(keys);
        setAllowed({ card, keys: new Set([...yes ?? [], ...keys]) });
      },
    },
  };
}

// ---------- Words ----------

/// `value` as it goes out, with each character that hides or turns text written out. A message
/// keeps its line breaks.
const plain = (value: unknown, breaks = false) => (typeof value === "string" ? value : JSON.stringify(value) ?? "nothing").replace(/[\p{C}\p{Zl}\p{Zp}\u{34f}\u{115f}\u{1160}\u{17b4}\u{17b5}\u{2800}\u{3164}\u{ffa0}\u{fe00}-\u{fe0f}]/gu, char => breaks && char === "\n" ? char : `<U+${char.codePointAt(0)?.toString(16).toUpperCase().padStart(4, "0")}>`);

/// The most of a name the card chose that a button shows.
const SHOWN_NAME = 40;
const cut = (text: string) => text.length > SHOWN_NAME ? `${text.slice(0, SHOWN_NAME)}…` : text;

/// The longest name a host can have.
const HOST_LENGTH = 253;
/// `address` as a page the app may open or read, `null` when it cannot be one.
function page(address: unknown, protocols: readonly string[]): URL | null {
  if (typeof address !== "string") return null;
  try {
    const url = new URL(address.trim());
    return protocols.includes(url.protocol) && url.host.length <= HOST_LENGTH && !url.username && !url.password ? url : null;
  } catch {
    return null;
  }
}

/// Whom a query reaches: `group` is one host, app or list, and `what` is what it asks there.
interface Reach { rank: number; group: string; what: string | null }

/// Whom `ask` reaches, by the name as the server reads it; `null` for one that cannot be read, which
/// is never offered.
function reach({ tool, args }: Ask): Reach | null {
  if (!PLAIN_NAME.test(tool)) return null;

  switch (tool) {
    case "fetch_json": {
      const url = page(args.url, ["https:"]);
      return url && { rank: 0, group: url.host, what: null };
    }
    case "stock_quote": return { rank: 1, group: "Yahoo Finance", what: typeof args.symbol === "string" && /^[A-Za-z0-9.^=-]{1,12}$/.test(args.symbol) ? `the price of ${args.symbol}` : "a stock price" };
    case "list_places": return { rank: 3, group: "your saved places", what: null };
    case "list_routines": return { rank: 3, group: "your routines", what: null };
    default: {
      // A server's tool is named MCP_SERVER_ACTION, an app's APP_ACTION.
      const server = /^mcp_([^_]+)_(.+)$/i.exec(tool), [app, ...action] = toolLabel(tool).split(": ");
      if (server) return { rank: 2, group: `the MCP server ${cut(server[1].toLowerCase())}`, what: cut(server[2].toLowerCase().replaceAll("_", " ")) };
      return { rank: 2, group: cut(app), what: action.length ? cut(action.join(": ")) : null };
    }
  }
}

/// The most hosts, apps and lists one press reaches, so that the button names each.
const GROUPS = 4;

/// The questions one press answers now, whom they reach in words, and how many wait or cannot be read.
function nextOf(waiting: readonly Ask[]): { now: Ask[]; words: string; later: number; unread: number } {
  const read = waiting.flatMap(ask => { const to = reach(ask); return to ? [{ ask, to }] : []; });
  const groups = [...new Set(read.map(({ to }) => to.group))].slice(0, GROUPS);
  const now = read.filter(({ to }) => groups.includes(to.group));

  const named = groups.map(group => {
    const [first, ...others] = now.filter(({ to }) => to.group === group).map(({ to }) => to), what = [...new Set([first, ...others].flatMap(to => to.what ?? []))];
    const said = what.length > 1 ? `${what[0]} and ${what.length - 1} more` : what[0];
    return { rank: first.rank, text: said === undefined ? group : `${group} (${said})` };
  }).sort((a, b) => a.rank - b.rank);

  return { now: now.map(({ ask }) => ask), words: named.map(({ text }) => text).join(", "), later: read.length - now.length, unread: waiting.length - read.length };
}

// ---------- Questions ----------

/// One question over a card: `children` whole, and a press on `yes` in the app's own words.
function Question({ id, title, note, yes, run, cancel, children }: { id: string; title: string; note: string | null; yes: string; run(byKey: boolean): void; cancel: (() => void) | null; children: ReactNode }) {
  const [whole, setWhole] = useState(false), box = useRef<HTMLDivElement>(null);
  const seen = useCallback((all: boolean) => setWhole(all), []);
  // A press lower on the card brought it.
  useLayoutEffect(() => { if (cancel && box.current) { bringIntoView(box.current); box.current.focus({ preventScroll: true }); } }, []);

  return <div className="oui-asks" role="group" aria-label={title} ref={box} tabIndex={-1}>
    <b>{title}</b>
    <Folded id={id} className="oui-asked" holder=".oui-block" content={id} whole={seen}>{children}</Folded>
    {note && <p>{note}</p>}
    <div className="oui-ask-acts"><button type="button" className="dbtn" disabled={!whole} title={whole ? undefined : "Show all of the text first"} onClick={pressedInView(run)}>{yes}</button>{cancel && <button type="button" className="dbtn quiet" onClick={pressed(cancel)}>Cancel</button>}</div>
  </div>;
}

/// Gives the focus to the card, once the button that had it is gone.
function focusCard(from: HTMLElement | null, byKey: boolean) {
  const card = from?.closest<HTMLElement>(".oui-block");
  if (card && (document.activeElement === document.body || card.contains(document.activeElement))) card.focus({ preventScroll: !byKey });
}

/// The queries of a card that wait, over it. `current` holds what the card's queries ask for now, so
/// one that the card gave up, as when the reader picked another value, does not stay.
export function AskToLoad({ asks, current, kept }: { asks: Asks; current: readonly { tool: string; args: Args }[]; kept: boolean }) {
  const wanted = new Set(current.map(({ tool, args }) => requestKey(tool, args))), once = useRef(new Set<string>()), at = useRef<HTMLDivElement>(null);
  for (const key of wanted) once.current.add(key);
  const waiting = asks.list.filter((ask, index) => (wanted.has(ask.key) || !once.current.has(ask.key)) && asks.list.findIndex(each => each.key === ask.key) === index);
  const { now, words, later, unread } = nextOf(waiting), id = now.map(ask => ask.key).join("\n");
  const notes = [
    now.length ? kept ? "Whoever gets a request reads all of it. This dashboard can repeat the same request without asking." : "Whoever gets a request reads all of it. While the card is open, it can repeat the same request." : "",
    later ? `${later} more ${later === 1 ? "request comes" : "requests come"} after these.` : "",
    unread ? `${unread} ${unread === 1 ? "request cannot be read, so it is" : "requests cannot be read, so they are"} not loaded.` : "",
  ].filter(Boolean).join(" ");

  return <div ref={at}>
    {/* Other requests are another question, folded again. */}
    {now.length > 0 && <Question key={id} id={id} title={`This ${kept ? "dashboard" : "card"} wants to load data`} note={notes} yes={`Load from ${words}`} cancel={null} run={byKey => { asks.allow(now); focusCard(at.current, byKey); }}>
      <ul>{now.map(ask => <li key={ask.key}><code>{plain(ask.tool)} {plain(JSON.stringify(ask.args))}</code></li>)}</ul>
    </Question>}
    {!now.length && notes && <p className="oui-asks">{notes}</p>}
  </div>;
}

/// The pictures of a card that wait, over it: one press for all of those from the hosts it names.
export function AskForPictures({ asks, kept }: { asks: PictureAsks; kept: boolean }) {
  const at = useRef<HTMLDivElement>(null), now = asks.list.slice(0, GROUPS), later = asks.list.length - now.length, id = JSON.stringify(now);
  const host = now.length === 1 ? "The host" : "Each host";
  const notes = [
    now.some(ask => ask.fixed) ? `${host} can learn from these pictures what your data says.` : "",
    now.some(ask => ask.holding.length) ? `These addresses hold your data, or were picked by it. ${host} reads all of an address.` : "",
    later ? `${later} more ${later === 1 ? "host comes" : "hosts come"} after ${now.length === 1 ? "this" : "these"}.` : "",
  ].filter(Boolean).join(" ");

  return <div ref={at}>{now.length > 0 && <Question key={id} id={id} title={`This ${kept ? "dashboard" : "card"} wants to load pictures`} note={notes} yes={`Load pictures from ${now.map(({ host }) => host).join(", ")}`} cancel={null} run={byKey => { asks.allow(now); focusCard(at.current, byKey); }}>
    <ul>{now.flatMap(({ host, fixed, holding }) => [
      ...fixed ? [<li key={host}>{fixed} {fixed === 1 ? "picture" : "pictures"} from {host}</li>] : [],
      ...holding.map(address => <li key={address}><code>{plain(address)}</code></li>),
    ])}</ul>
  </Question>}</div>;
}

/// What a press on the card would do, in the order it asked: open a page, or send a message as the user.
export type Offer = { kind: "open"; address: string } | { kind: "send"; message: string; done: () => void };

/// `offers` with `offer`, once: a second press on the same button asks nothing more.
export const withOffer = (offers: readonly Offer[], offer: Offer): readonly Offer[] =>
  offers.some(each => each.kind === "open" ? offer.kind === "open" && each.address === offer.address : offer.kind === "send" && each.message === offer.message) ? offers : [...offers, offer];

/// The first of `offers`, whole, before it happens. Cancel gives up all of them.
export function AskToAct({ offers, act, cancel }: { offers: readonly Offer[]; act(offer: Offer): void; cancel(): void }) {
  const [offer] = offers, at = useRef<HTMLDivElement>(null);
  const run = (byKey: boolean) => { if (offer) act(offer); focusCard(at.current, byKey); };
  const stop = () => { cancel(); focusCard(at.current, true); };
  const id = offer ? `${offers.length}:${JSON.stringify(offer)}` : "";

  const question = () => {
    if (!offer) return null;
    if (offer.kind === "send") return <Question key={id} id={id} title="This card wants to send a message as you" note={null} yes="Send this message" run={run} cancel={stop}><p className="oui-asked-text">{plain(offer.message, true)}</p></Question>;
    const url = page(offer.address, ["https:", "http:"]);
    if (!url) return <p className="oui-asks">This card wants to open an address that cannot be read, so it does not open. <button type="button" className="dbtn small" onClick={pressed(stop)}>Close</button></p>;
    return <Question key={id} id={id} title="This card wants to open a page" note="The page reads all of the address." yes={`Open ${url.host}`} run={run} cancel={stop}><code>{url.href}</code></Question>;
  };
  return <div ref={at}>{question()}</div>;
}

/// The address `offer` opens, as it was shown.
export const shownPage = (address: string) => page(address, ["https:", "http:"])?.href ?? null;

/// Asks before a dashboard's web page gets the data it declared under `names`. The page can send it
/// anywhere, and the app does not know which app a name stands for.
export function AskToRead({ names, allow }: { names: readonly string[]; allow(): void }) {
  const id = names.join("\n");
  return <div className="oui-block dash-asks">
    <Question key={id} id={id} title="This dashboard wants to read your data" note="It is a web page: it can send what it reads to any address." yes="Let it read this" run={allow} cancel={null}><ul>{names.map(name => <li key={name}>{plain(name)}</li>)}</ul></Question>
  </div>;
}
