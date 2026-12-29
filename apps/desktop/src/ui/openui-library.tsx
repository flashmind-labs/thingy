// Thingy's OpenUI component library, for the official OpenUI Lang runtime.
// The runtime parses a block, keeps its `$state` and runs its actions; these
// components draw it with the skin's tokens. The assistant's instructions for
// writing a block are generated from this library, so the two cannot drift:
// `npm run openui-prompt` writes them where the server includes them.
import { createContext, lazy, Suspense, useContext, useEffect, useId, useMemo, useRef, useState, type CSSProperties, type FormEvent, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { action, createLibrary, defineComponent, reactive, tagSchemaId, useFormName, useIsStreaming, useStateField, useTriggerAction, FormNameContext } from "@openuidev/react-lang";
import { z } from "zod/v4";
import { ChartPlot } from "../chat/chart-plot.tsx";
import { chartColor, type Chart } from "../chat/charts.ts";
import { heldPicture } from "../share/held-picture.ts";
import { pressedInView, settle } from "../share/steady.ts";
import { sourceSite } from "./format.ts";
import { linePlot } from "./openui-lines.ts";
import { eventPick, mediaPick, placePick, productPick, type Pick } from "./openui-picks.ts";
import { OpenUiMap, type MapPin } from "./openui-map.tsx";

export { Renderer, useDataSources } from "@openuidev/react-lang";

// ---------- Shared argument types ----------

const TONES = ["ok", "warn", "err", "accent", "muted"] as const;
const Tone = z.enum(TONES);
tagSchemaId(Tone, "Tone");

const toneClass = (tone: z.infer<typeof Tone> | undefined): string => tone ? ` tone-${tone}` : "";

/// A value the assistant may write as text or as a number.
const Scalar = z.union([z.string(), z.number()]);

const WAIT_HINT = "Wait for the reply to finish";

/// Only http(s) web URLs are safe to open or load as product thumbnails.
function safeWebUrl(raw: string | undefined): string | null {
  if (!raw) return null;
  try {
    const parsed = new URL(raw.trim());
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? parsed.toString() : null;
  } catch {
    return null;
  }
}

/// Whether pictures wait for a press, as in a chat another person shared: the assistant can
/// repeat an address of theirs, or put what it read into one.
export const HoldPictures = createContext(false);

/// How a form sends its message in such a chat: it is shown first, and `done` runs once it went out.
export const SendContext = createContext<((message: string, done: () => void) => void) | null>(null);

/// Whether a picture may load, and the place that shows until then.
function useHeldPicture(url: string | null, alt: string): ReactNode | null {
  const hold = useContext(HoldPictures);
  const [loaded, setLoaded] = useState<string | null>(null), [read, setRead] = useState<string | null>(null);
  if (!hold || url === null || loaded === url) return null;
  const place = heldPicture(url, alt);
  if (!place) return null;
  const all = place.rest === null || read === url;
  const load = (event: MouseEvent<HTMLElement>) => {
    event.stopPropagation();
    const button = event.currentTarget;
    // A long address shows whole first, as its end can hold what the card loaded.
    pressedInView(() => { if (all) return setLoaded(url); setRead(url); settle(button); })(event);
  };
  return <button type="button" className="dheldpic" title="Load picture" aria-label={place.label} onClick={load}><b>{all ? place.rest ?? place.address : place.address}</b><small>{place.alt}</small></button>;
}

/// A product thumbnail over its placeholder once loaded; a broken one collapses away.
function ProductThumb({ url }: { url: string }) {
  const [state, setState] = useState<"loading" | "shown" | "broken">("loading");
  useEffect(() => { setState("loading"); }, [url]);
  const held = useHeldPicture(url, "");
  if (held) return held;
  if (state === "broken") return null;
  return (
    <span className="oui-prod-img">
      <img
        src={url}
        alt=""
        loading="lazy"
        className={state === "shown" ? "on" : undefined}
        onLoad={() => setState("shown")}
        onError={() => setState("broken")}
      />
    </span>
  );
}

// ---------- Layout ----------

const Stack = defineComponent({
  name: "Stack",
  description: "Layout, a column unless direction is \"row\"",
  props: z.object({ children: z.array(z.any()), direction: z.enum(["column", "row"]).optional(), gap: z.enum(["s", "m", "l"]).optional() }),
  component: ({ props, renderNode }) => (
    <div className={`oui-stack dir-${props.direction ?? "column"} gap-${props.gap ?? "m"}`}>{renderNode(props.children)}</div>
  ),
});

const Grid = defineComponent({
  name: "Grid",
  description: "Side by side, 1 to 4 columns",
  props: z.object({ children: z.array(z.any()), columns: z.number().optional() }),
  component: ({ props, renderNode }) => {
    const columns = props.columns && props.columns >= 1 && props.columns <= 4 ? Math.round(props.columns) : null;
    const style: CSSProperties | undefined = columns ? { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` } : undefined;
    return <div className="oui-grid" style={style}>{renderNode(props.children)}</div>;
  },
});

const SPLIT_RATIO = { "1:1": "even", "2:1": "wide", "3:1": "widest" } as const;

const Split = defineComponent({
  name: "Split",
  description: "Main content with a sidebar, one column when narrow; ratio is \"2:1\" unless given",
  props: z.object({ main: z.array(z.any()), side: z.array(z.any()), ratio: z.enum(["1:1", "2:1", "3:1"]).optional() }),
  component: ({ props, renderNode }) => (
    // The outer element is the container whose width decides between one column and two.
    <div className="oui-split">
      <div className={`oui-split-areas ratio-${SPLIT_RATIO[props.ratio ?? "2:1"]}`}>
        <div className="oui-stack dir-column gap-m">{renderNode(props.main)}</div>
        <div className="oui-stack dir-column gap-m">{renderNode(props.side)}</div>
      </div>
    </div>
  ),
});

const Section = defineComponent({
  name: "Section",
  description: "A group the user can fold; open unless open is false",
  props: z.object({ title: z.string(), children: z.array(z.any()), open: z.boolean().optional() }),
  component: ({ props, renderNode }) => {
    const [picked, setPicked] = useState<boolean | null>(null), body = useId();
    const open = picked ?? props.open ?? true;

    return (
      <section className="oui-section">
        <button type="button" className="oui-section-head" aria-expanded={open} aria-controls={body} onClick={() => setPicked(!open)}>
          <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
            <path d="M6 4L10 8L6 12" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
          {props.title}
        </button>
        {/* A folded section stays mounted, so a form keeps and sends its fields. One that a form
            will not send as it is unfolds, since the browser cannot point at a hidden field. */}
        <div id={body} className="oui-stack dir-column gap-m" hidden={!open} onInvalidCapture={() => setPicked(true)}>{renderNode(props.children)}</div>
      </section>
    );
  },
});

const Card = defineComponent({
  name: "Card",
  description: "A group that belongs together",
  props: z.object({ children: z.array(z.any()) }),
  component: ({ props, renderNode }) => <div className="oui-card">{renderNode(props.children)}</div>,
});

const Divider = defineComponent({
  name: "Divider",
  description: "",
  props: z.object({}),
  component: () => <hr className="oui-divider" />,
});

/// The label of the tab around a component, which groups a form's choices in what it sends.
const TabLabelContext = createContext<string | null>(null);

const Tab = defineComponent({
  name: "Tab",
  description: "",
  props: z.object({ label: z.string(), children: z.array(z.any()) }),
  component: ({ props, renderNode }) => (
    <TabLabelContext.Provider value={props.label}>
      <div className="oui-stack dir-column gap-m">{renderNode(props.children)}</div>
    </TabLabelContext.Provider>
  ),
});

const Tabs = defineComponent({
  name: "Tabs",
  description: "Views to switch between",
  props: z.object({ tabs: z.array(Tab.ref) }),
  component: ({ props, renderNode }) => {
    const [picked, setPicked] = useState(0);
    const open = Math.min(picked, Math.max(0, props.tabs.length - 1));

    return (
      <div className="oui-tabs">
        <div className="oui-tablist" role="tablist">
          {props.tabs.map((tab, index) => (
            <button type="button" key={index} role="tab" className="oui-tab" aria-selected={index === open} onClick={() => setPicked(index)}>{tab.props.label}</button>
          ))}
        </div>
        {/* Every tab stays mounted, so what was picked in one is kept, and sent, while another is open. */}
        {props.tabs.map((tab, index) => <div role="tabpanel" key={index} hidden={index !== open}>{renderNode(tab)}</div>)}
      </div>
    );
  },
});

// ---------- Content ----------

const Heading = defineComponent({
  name: "Heading",
  description: "",
  props: z.object({ title: z.string(), subtitle: z.string().optional() }),
  component: ({ props }) => (
    <div className="oui-heading">
      <b className="oui-heading-title">{props.title}</b>
      {props.subtitle && <span className="oui-heading-sub">{props.subtitle}</span>}
    </div>
  ),
});

const Text = defineComponent({
  name: "Text",
  description: "",
  props: z.object({ text: Scalar, tone: Tone.optional() }),
  component: ({ props }) => <p className={`oui-text${toneClass(props.tone)}`}>{props.text}</p>,
});

const ImageView = defineComponent({
  name: "Image",
  description: "Photo from an https URL; collapses if broken",
  props: z.object({
    url: z.string(),
    alt: z.string().optional(),
    caption: z.string().optional(),
    height: z.number().optional(),
  }),
  component: ({ props }) => {
    const href = safeWebUrl(props.url);
    const [state, setState] = useState<"loading" | "shown" | "broken">("loading");
    useEffect(() => { setState("loading"); }, [href]);
    const held = useHeldPicture(href, props.alt ?? props.caption ?? "");
    if (held) return held;
    if (!href || state === "broken") return null;
    const height = props.height && props.height >= 80 && props.height <= 480 ? Math.round(props.height) : null;
    const style: CSSProperties | undefined = height ? { height } : undefined;
    return (
      <figure className="oui-image">
        <span className="oui-image-frame" style={style}>
          <img
            src={href}
            alt={props.alt ?? props.caption ?? ""}
            loading="lazy"
            className={state === "shown" ? "on" : undefined}
            onLoad={() => setState("shown")}
            onError={() => setState("broken")}
          />
        </span>
        {props.caption && <figcaption className="oui-image-cap">{props.caption}</figcaption>}
      </figure>
    );
  },
});

const Pin = defineComponent({
  name: "Pin",
  description: "A map marker; clicking sets Map's selected binding to id (or label)",
  props: z.object({
    label: z.string(),
    lat: z.number(),
    lng: z.number(),
    detail: z.string().optional(),
    tone: Tone.optional(),
    id: Scalar.optional(),
  }),
  component: () => null,
});

const MapView = defineComponent({
  name: "Map",
  description: "Interactive map of Pin markers; bind selected to a $variable to sync with cards",
  props: z.object({
    pins: z.array(Pin.ref),
    selected: reactive(z.string().optional()),
    title: z.string().optional(),
    height: z.number().optional(),
  }),
  component: ({ props }) => {
    const trigger = useTriggerAction();
    const fallbackName = useId();
    const field = useStateField(fallbackName, props.selected);
    const selectedId = asText(field.value);
    const height = props.height && props.height >= 180 && props.height <= 640 ? Math.round(props.height) : 280;

    const pins = useMemo<MapPin[]>(() => props.pins.flatMap(({ props: pin }) => {
      if (
        typeof pin.lat !== "number" || typeof pin.lng !== "number"
        || !Number.isFinite(pin.lat) || !Number.isFinite(pin.lng)
        || pin.lat < -90 || pin.lat > 90 || pin.lng < -180 || pin.lng > 180
      ) {
        return [];
      }
      const label = pin.label.trim();
      if (!label) return [];
      const id = pin.id !== undefined ? String(pin.id) : label;
      return [{
        id,
        label,
        lat: pin.lat,
        lng: pin.lng,
        detail: pin.detail?.trim() || null,
        tone: pin.tone ?? null,
      }];
    }), [props.pins]);

    return (
      <OpenUiMap
        pins={pins}
        selectedId={selectedId}
        title={props.title?.trim() || null}
        height={height}
        onSelect={id => field.setValue(id)}
        onOpenUrl={(url, label) => void trigger(label, undefined, { type: "open_url", params: { url } })}
      />
    );
  },
});

const Badge = defineComponent({
  name: "Badge",
  description: "",
  props: z.object({ text: Scalar, tone: Tone.optional() }),
  component: ({ props }) => <span className={`oui-badge${toneClass(props.tone)}`}>{props.text}</span>,
});

const Callout = defineComponent({
  name: "Callout",
  description: "A notice",
  props: z.object({ tone: Tone, text: z.string(), title: z.string().optional() }),
  component: ({ props }) => (
    <div className={`oui-callout${toneClass(props.tone)}`}>
      {props.title && <b className="oui-callout-title">{props.title}</b>}
      <span>{props.text}</span>
    </div>
  ),
});

const Stat = defineComponent({
  name: "Stat",
  description: "One number; put several in a Grid",
  props: z.object({ label: z.string(), value: Scalar, detail: z.string().optional(), tone: Tone.optional() }),
  component: ({ props }) => (
    <div className="oui-stat">
      <span className="oui-stat-label">{props.label}</span>
      <span className="oui-stat-value">{props.value}</span>
      {props.detail && <span className={`oui-stat-detail${toneClass(props.tone)}`}>{props.detail}</span>}
    </div>
  ),
});

const Row = defineComponent({
  name: "Row",
  description: "An item with a short badge",
  props: z.object({ title: z.string(), subtitle: z.string().optional(), badge: Scalar.optional(), tone: Tone.optional() }),
  component: ({ props }) => (
    <div className="oui-row">
      <div className="oui-row-main">
        <span className="oui-row-title">{props.title}</span>
        {props.subtitle && <span className="oui-row-sub">{props.subtitle}</span>}
      </div>
      {props.badge !== undefined && props.badge !== "" && <span className={`oui-badge${toneClass(props.tone)}`}>{props.badge}</span>}
    </div>
  ),
});

const ProductRow = defineComponent({
  name: "ProductRow",
  description: "Clickable product item; opens url",
  props: z.object({
    title: z.string(),
    url: z.string(),
    subtitle: z.string().optional(),
    price: Scalar.optional(),
    image: z.string().optional(),
    badge: Scalar.optional(),
    tone: Tone.optional(),
  }),
  component: ({ props }) => {
    const trigger = useTriggerAction(), held = useContext(HoldPictures);
    const href = safeWebUrl(props.url);
    const image = safeWebUrl(props.image);
    const detail = props.subtitle?.trim() || (href ? sourceSite(href) : "");
    const body = (
      <>
        {image && !(held && href) && <ProductThumb url={image} />}
        <div className="oui-row-main">
          <span className="oui-prod-title">{props.title}</span>
          {detail && <span className="oui-row-sub">{detail}</span>}
        </div>
        <div className="oui-prod-side">
          {props.price !== undefined && props.price !== "" && <span className="oui-prod-price">{props.price}</span>}
          {props.badge !== undefined && props.badge !== "" && <span className={`oui-badge${toneClass(props.tone)}`}>{props.badge}</span>}
          {href && (
            <svg className="oui-prod-ext" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
              <path d="M5 11L11 5M6.5 5H11V9.5" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          )}
        </div>
      </>
    );

    if (!href) return <div className="oui-row oui-product-row">{body}</div>;
    const row = (
      <button
        type="button"
        className="oui-row oui-product-row clickable"
        title={href}
        onClick={() => void trigger(props.title, undefined, { type: "open_url", params: { url: href } })}
      >
        {body}
      </button>
    );
    // The place of a held picture is a button of its own, so it stands beside the row's.
    return held && image ? <div className="oui-held-row"><ProductThumb url={image} />{row}</div> : row;
  },
});

const KV = defineComponent({
  name: "KV",
  description: "A detail line",
  props: z.object({ label: z.string(), value: Scalar, tone: Tone.optional() }),
  component: ({ props }) => (
    <div className="oui-kv">
      <span className="oui-kv-label">{props.label}</span>
      <span className={`oui-kv-val${toneClass(props.tone)}`}>{props.value}</span>
    </div>
  ),
});

const List = defineComponent({
  name: "List",
  description: "",
  props: z.object({ rows: z.array(z.union([Row.ref, KV.ref, ProductRow.ref])) }),
  component: ({ props, renderNode }) => <div className="oui-list">{renderNode(props.rows)}</div>,
});

// ---------- Cards ----------

/// Loaded when drawn: they ask the app for a missing picture and how far a place is.
const PickCardView = lazy(() => import("./openui-cards.tsx").then(view => ({ default: view.PickCardView })));

/// A card a click opens at `pick.href`; nothing without a web page to open.
function PickCard({ pick, url }: { pick: Pick; url: string }) {
  const trigger = useTriggerAction();
  const streaming = useIsStreaming();
  const page = safeWebUrl(url);
  if (!page) return null;
  const open = (href: string) => void trigger(pick.title, undefined, { type: "open_url", params: { url: href } });
  return <Suspense fallback={null}><PickCardView pick={pick} page={page} streaming={streaming} open={open} /></Suspense>;
}

const picture = { image: z.string().optional(), rating: z.number().optional(), reviews: z.number().optional(), note: z.string().optional() };
const facts = z.array(z.string()).optional();

const ProductCard = defineComponent({
  name: "ProductCard",
  description: "Something to buy; currency is an ISO code, was the price before a discount",
  props: z.object({
    title: z.string(),
    url: z.string(),
    details: z.object({ store: z.string().optional(), price: z.number().optional(), was: z.number().optional(), currency: z.string().optional(), ...picture }).optional(),
  }),
  component: ({ props }) => <PickCard url={props.url} pick={productPick(props)} />,
});

const PlaceCard = defineComponent({
  name: "PlaceCard",
  description: "Somewhere to go; opens in Maps",
  props: z.object({
    title: z.string(),
    url: z.string(),
    details: z.object({
      subtitle: z.string().optional(), facts, ...picture, address: z.string().optional(), lat: z.number().optional(), lng: z.number().optional(),
      hours: z.string().optional(), open: z.boolean().optional(), booking: z.string().optional(),
    }).optional(),
  }),
  component: ({ props }) => <PickCard url={props.url} pick={placePick(props)} />,
});

const MediaCard = defineComponent({
  name: "MediaCard",
  description: "A film, show, book or podcast; watch names the service",
  props: z.object({
    title: z.string(),
    url: z.string(),
    details: z.object({ subtitle: z.string().optional(), facts, ...picture, year: z.number().optional(), creator: z.string().optional(), watch: z.string().optional(), watchUrl: z.string().optional() }).optional(),
  }),
  component: ({ props }) => <PickCard url={props.url} pick={mediaPick(props)} />,
});

const EventCard = defineComponent({
  name: "EventCard",
  description: "Something on at a time; start is RFC 3339 with the event's own offset",
  props: z.object({
    title: z.string(),
    url: z.string(),
    details: z.object({ subtitle: z.string().optional(), facts, ...picture, start: z.string().optional(), venue: z.string().optional(), tickets: z.string().optional() }).optional(),
  }),
  component: ({ props }) => <PickCard url={props.url} pick={eventPick(props)} />,
});

/// What the card `type` written with `props` says; null for any other component, or one that is not whole.
export function writtenPick(type: unknown, props: unknown): { pick: Pick; url: string } | null {
  switch (type) {
    case ProductCard.name: return readPick(ProductCard.props.safeParse(props), productPick);
    case PlaceCard.name: return readPick(PlaceCard.props.safeParse(props), placePick);
    case MediaCard.name: return readPick(MediaCard.props.safeParse(props), mediaPick);
    case EventCard.name: return readPick(EventCard.props.safeParse(props), eventPick);
    default: return null;
  }
}

function readPick<Props extends { url: string }>(read: { success: true; data: Props } | { success: false }, pick: (props: Props) => Pick) {
  const url = read.success ? safeWebUrl(read.data.url) : null;
  return read.success && url ? { pick: pick(read.data), url } : null;
}

const Cards = defineComponent({
  name: "Cards",
  description: "Two to five things to pick from, side by side",
  props: z.object({ cards: z.array(z.union([ProductCard.ref, PlaceCard.ref, MediaCard.ref, EventCard.ref])) }),
  component: ({ props, renderNode }) => <div className="oui-picks">{renderNode(props.cards)}</div>,
});

const Table = defineComponent({
  name: "Table",
  description: "",
  props: z.object({ columns: z.array(z.string()), rows: z.array(z.array(z.union([z.string(), z.number(), Badge.ref]))) }),
  component: ({ props, renderNode }) => (
    <div className="oui-table-wrap">
      <table className="oui-table">
        {props.columns.length > 0 && (
          <thead>
            <tr>{props.columns.map((column, index) => <th key={index}>{column}</th>)}</tr>
          </thead>
        )}
        <tbody>
          {props.rows.map((row, rowIndex) => (
            <tr key={rowIndex}>{row.map((cell, cellIndex) => <td key={cellIndex}>{renderNode(cell)}</td>)}</tr>
          ))}
        </tbody>
      </table>
    </div>
  ),
});

const Bar = defineComponent({
  name: "Bar",
  description: "Bar(label, value, tone), or Bar(label, before, after, tone) to compare",
  props: z.object({ label: z.string(), value: z.number(), after: z.union([z.number(), Tone]).optional(), tone: Tone.optional() }),
  component: () => null,
});

const BarChart = defineComponent({
  name: "BarChart",
  description: "",
  props: z.object({ title: z.string(), bars: z.array(Bar.ref) }),
  component: ({ props }) => {
    // A bar's third argument is its tone, or the newer of two numbers.
    const bars = props.bars.map(({ props: bar }) => typeof bar.after === "number"
      ? { label: bar.label, previous: bar.value, value: bar.after, tone: bar.tone }
      : { label: bar.label, previous: null, value: bar.value, tone: bar.after ?? bar.tone });
    const compares = bars.some(bar => bar.previous !== null);
    const max = Math.max(1, ...bars.flatMap(bar => [Math.abs(bar.value), Math.abs(bar.previous ?? 0)]));
    const share = (value: number) => Math.max(0, Math.min(1, Math.abs(value) / max));

    return (
      <div className="oui-chart">
        <div className="oui-chart-head">
          <span>{props.title}</span>
          {compares && <span className="oui-chart-legend">before and after</span>}
        </div>
        <div className="oui-chart-bars">
          {bars.map((bar, index) => (
            <div className="oui-bar-row" key={index}>
              <span className="oui-bar-label" title={bar.label}>{bar.label}</span>
              <div className="oui-bar-track">
                {bar.previous !== null && <span className="oui-bar-prev" style={{ transform: `scaleX(${share(bar.previous)})` }} />}
                <span className={`oui-bar-curr${toneClass(bar.tone)}`} style={{ transform: `scaleX(${share(bar.value)})` }} />
              </div>
              <span className="oui-bar-num">{bar.previous !== null ? `${bar.previous} to ${bar.value}` : String(bar.value)}</span>
            </div>
          ))}
        </div>
      </div>
    );
  },
});

const Line = defineComponent({
  name: "Line",
  description: "points are numbers, or {time, value} with time in ms or as an ISO date",
  props: z.object({ name: z.string(), points: z.array(z.any()) }),
  component: () => null,
});

const ALL_LINES: ReadonlySet<number> = new Set();

const LineChart = defineComponent({
  name: "LineChart",
  description: "Values over time; unit is a currency code, \"%\" or a word, labels name plain-number points; kind \"bar\" draws those as bars side by side",
  props: z.object({ title: z.string(), lines: z.array(Line.ref), unit: z.string().optional(), labels: z.array(z.string()).optional(), kind: z.enum(["line", "bar"]).optional() }),
  component: ({ props }) => {
    const chart = useMemo<Chart | null>(() => {
      const plot = linePlot(props.lines.map(({ props: line }) => ({ name: line.name, points: line.points })), props.labels ?? []);
      if (!plot) return null;
      const kind = props.kind === "bar" && plot.x === "category" ? "bar" : plot.series.length === 1 ? "area" : "line";
      return { ...plot, title: props.title, kind, unit: props.unit ?? "", stock: null, source: "" };
    }, [props.title, props.lines, props.unit, props.labels, props.kind]);

    return (
      <div className="oui-chart dchart">
        <div className="oui-chart-head">
          <span>{props.title}</span>
          {chart && chart.series.length > 1 && (
            <span className="oui-lines-legend">
              {chart.series.map((line, index) => <span key={index}><i style={{ background: chartColor(index) }} />{line.name}</span>)}
            </span>
          )}
        </div>
        {chart ? <ChartPlot chart={chart} off={ALL_LINES} waiting={false} /> : <div className="oui-chart-empty">No data yet</div>}
      </div>
    );
  },
});

/// Symbols one chart compares at most, as the server's `stock_quote` reads.
const MAX_STOCKS = 4;

/// Loaded when drawn: it talks to the app, which the scripts that read this library do not have.
const StockChartView = lazy(() => import("./openui-stock.tsx").then(view => ({ default: view.StockChartView })));

const StockChart = defineComponent({
  name: "StockChart",
  description: "Live prices of 1 to 4 Yahoo Finance tickers, such as AAPL, BTC-USD or ^GSPC; several compare as percent change; range is \"1mo\" unless given",
  props: z.object({ symbols: z.array(z.string()), range: z.enum(["1d", "5d", "1mo", "6mo", "ytd", "1y", "5y", "max"]).optional() }),
  component: ({ props }) => {
    const streaming = useIsStreaming();
    const symbols = [...new Set(props.symbols.map(symbol => symbol.trim().toUpperCase()).filter(Boolean))].slice(0, MAX_STOCKS);

    return (
      <div className="oui-chart dchart">
        {/* A ticker still being written is not one to look up. */}
        {streaming || !symbols.length
          ? <div className="oui-chart-empty">{streaming ? "Reading prices" : "No data yet"}</div>
          : <Suspense fallback={<div className="oui-chart-empty">Reading prices</div>}><StockChartView symbols={symbols} range={props.range ?? "1mo"} /></Suspense>}
      </div>
    );
  },
});

const TimelineEvent = defineComponent({
  name: "Event",
  description: "time is shown as written",
  props: z.object({ time: z.string(), title: z.string(), detail: z.string().optional(), tone: Tone.optional() }),
  component: ({ props }) => (
    <li className={`oui-event${toneClass(props.tone)}`}>
      <span className="oui-event-time">{props.time}</span>
      <span className="oui-event-title">{props.title}</span>
      {props.detail && <span className="oui-event-detail">{props.detail}</span>}
    </li>
  ),
});

const Timeline = defineComponent({
  name: "Timeline",
  description: "Events in the order given, for a trip, an agenda or a delivery",
  props: z.object({ events: z.array(TimelineEvent.ref) }),
  component: ({ props, renderNode }) => <ol className="oui-timeline">{renderNode(props.events)}</ol>,
});

// ---------- Actions ----------

const BUTTON_LOOK = { primary: "dbtn pri", secondary: "dbtn", quiet: "dbtn quiet", danger: "dbtn warn" } as const;

const Button = defineComponent({
  name: "Button",
  description: "\"primary\" for the one you recommend",
  props: z.object({ label: z.string(), action: action().optional(), variant: z.enum(["primary", "secondary", "quiet", "danger"]).optional() }),
  component: ({ props }) => {
    const trigger = useTriggerAction(), form = useFormName(), streaming = useIsStreaming();
    // The parser lets a plain string through where an action belongs: it is the message to send.
    const written: unknown = props.action;
    const click = () => void (typeof written === "string" ? trigger(written, form) : trigger(props.label, form, props.action));

    return (
      <button type="button" className={`${BUTTON_LOOK[props.variant ?? "secondary"]} oui-btn`} disabled={streaming} title={streaming ? WAIT_HINT : undefined} onClick={click}>
        {props.label}
      </button>
    );
  },
});

const Link = defineComponent({
  name: "Link",
  description: "Opens a web page",
  props: z.object({ label: z.string(), url: z.string() }),
  component: ({ props }) => {
    const trigger = useTriggerAction();
    // The page opens the way a button's `@OpenUrl` does, never inside the app's own window.
    return <button type="button" className="oui-link" title={props.url} onClick={() => void trigger(props.label, undefined, { type: "open_url", params: { url: props.url } })}>{props.label}</button>;
  },
});

const Actions = defineComponent({
  name: "Actions",
  description: "A row of buttons",
  props: z.object({ buttons: z.array(z.union([Button.ref, Link.ref])) }),
  component: ({ props, renderNode }) => <div className="oui-actions">{renderNode(props.buttons)}</div>,
});

// ---------- Forms ----------

type FieldValue = string | boolean;

/// A field as the form around it sends it: a named value, or a choice made on one item,
/// grouped by the tab it sits in.
type FieldEntry =
  | { kind: "value"; name: string; value: FieldValue }
  | { kind: "choice"; group: string | null; label: string; picked: string };

/// The fields of the form around a field, by name, each with a reader of what it holds now.
const FormFieldsContext = createContext<Map<string, () => FieldEntry> | null>(null);
/// True once the form around a field has sent its answer.
const FormSentContext = createContext(false);

const asText = (value: unknown): string | null => typeof value === "string" ? value : typeof value === "number" ? String(value) : null;
const asFlag = (value: unknown): boolean | null => typeof value === "boolean" ? value : null;

/// Whether a field takes input: not while the reply streams, nor after its form was sent.
const useLocked = (): boolean => useIsStreaming() || useContext(FormSentContext);

/// A field's value and its setter. The value lives in the `$variable` the
/// block binds it to, or else in the runtime's form state, so it survives the
/// reply streaming on. A form around the field reads `entry` when it sends.
function useField<T extends FieldValue>(name: string, binding: unknown, narrow: (value: unknown) => T | null, fallback: T, entry: (value: T) => FieldEntry): [T, (next: T) => void] {
  const field = useStateField(name, binding), fields = useContext(FormFieldsContext);
  const value = narrow(field.value) ?? fallback, latest = useRef<FieldEntry>(entry(value));
  latest.current = entry(value);

  useEffect(() => {
    if (!fields) return;
    fields.set(name, () => latest.current);
    return () => { fields.delete(name); };
  }, [fields, name]);

  return [value, field.setValue];
}

const valueEntry = (name: string) => (value: FieldValue): FieldEntry => ({ kind: "value", name, value });

/// The message a form sends: a `- name: value` line per field, and a line per tab
/// listing its choices in plain words, such as `- Gmail: archive Promos (9), keep Receipts (5)`.
export function formMessage(form: string, entries: readonly FieldEntry[]): string {
  // A tab's line sits where its first choice is; later choices join it.
  const lines: (string | string[])[] = [], groups = new Map<string | null, string[]>();

  for (const entry of entries) {
    if (entry.kind === "value") {
      lines.push(`- ${entry.name}: ${typeof entry.value === "boolean" ? (entry.value ? "yes" : "no") : entry.value}`);
      continue;
    }

    let group = groups.get(entry.group);
    if (!group) {
      group = [entry.group === null ? "- " : `- ${entry.group}: `];
      groups.set(entry.group, group);
      lines.push(group);
    }
    group.push(`${entry.picked} ${entry.label}`);
  }

  const text = lines.map(line => typeof line === "string" ? line : `${line[0]}${line.slice(1).join(", ")}`);
  return text.length ? `Form ${form}:\n${text.join("\n")}` : `Submitted form ${form}.`;
}

const Form = defineComponent({
  name: "Form",
  description: "Its button sends the fields to you",
  props: z.object({ name: z.string(), fields: z.array(z.any()), submitLabel: z.string().optional() }),
  component: ({ props, renderNode }) => {
    const trigger = useTriggerAction(), streaming = useIsStreaming(), send = useContext(SendContext);
    const [fields] = useState(() => new Map<string, () => FieldEntry>());
    const [sent, setSent] = useState<string | null>(null);

    const submit = (event: FormEvent) => {
      event.preventDefault();
      if (streaming || sent !== null) return;
      const message = formMessage(props.name, [...fields.values()].map(read => read()));
      if (send) return send(message, () => setSent(message));
      setSent(message);
      void trigger(message, props.name);
    };

    return (
      <FormNameContext.Provider value={props.name}>
        <FormFieldsContext.Provider value={fields}>
          <FormSentContext.Provider value={sent !== null}>
            <form className="oui-form" data-sent={sent !== null ? "true" : undefined} onSubmit={submit}>
              {renderNode(props.fields)}
              {sent === null ? (
                <div className="oui-actions">
                  <button type="submit" className="dbtn pri oui-btn" disabled={streaming} title={streaming ? WAIT_HINT : undefined}>{props.submitLabel ?? "Send"}</button>
                </div>
              ) : (
                <div className="oui-sent" role="status">
                  <span className="oui-field-label">Sent</span>
                  <span className="oui-sent-text">{sent}</span>
                </div>
              )}
            </form>
          </FormSentContext.Provider>
        </FormFieldsContext.Provider>
      </FormNameContext.Provider>
    );
  },
});

function FieldLabel({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="oui-field">
      <span className="oui-field-label">{label}</span>
      {children}
    </label>
  );
}

const Input = defineComponent({
  name: "Input",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), value: reactive(z.string().optional()), placeholder: z.string().optional(), required: z.boolean().optional() }),
  component: ({ props }) => {
    const [value, setValue] = useField(props.name, props.value, asText, "", valueEntry(props.name)), streaming = useLocked();
    return (
      <FieldLabel label={props.label}>
        <input className="oui-input" type="text" name={props.name} value={value} placeholder={props.placeholder} required={props.required} disabled={streaming} autoComplete="off" spellCheck={false} onChange={event => setValue(event.currentTarget.value)} />
      </FieldLabel>
    );
  },
});

const TextArea = defineComponent({
  name: "TextArea",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), value: reactive(z.string().optional()), placeholder: z.string().optional(), rows: z.number().optional() }),
  component: ({ props }) => {
    const [value, setValue] = useField(props.name, props.value, asText, "", valueEntry(props.name)), streaming = useLocked();
    const rows = props.rows && props.rows >= 2 && props.rows <= 10 ? Math.round(props.rows) : 3;
    return (
      <FieldLabel label={props.label}>
        <textarea className="oui-textarea" name={props.name} rows={rows} value={value} placeholder={props.placeholder} disabled={streaming} autoComplete="off" spellCheck={false} onChange={event => setValue(event.currentTarget.value)} />
      </FieldLabel>
    );
  },
});

const Select = defineComponent({
  name: "Select",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), options: z.array(z.string()), value: reactive(z.string().optional()) }),
  component: ({ props }) => {
    const [held, setValue] = useField(props.name, props.value, value => { const text = asText(value); return text !== null && props.options.includes(text) ? text : null; }, props.options[0] ?? "", valueEntry(props.name));
    const streaming = useLocked();
    return (
      <FieldLabel label={props.label}>
        <select className="oui-input oui-select" name={props.name} value={held} disabled={streaming} onChange={event => setValue(event.currentTarget.value)}>
          {props.options.map(option => <option key={option} value={option}>{option}</option>)}
        </select>
      </FieldLabel>
    );
  },
});

const Toggle = defineComponent({
  name: "Toggle",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), description: z.string().optional(), on: reactive(z.boolean().optional()) }),
  component: ({ props }) => {
    const [on, setOn] = useField(props.name, props.on, asFlag, false, valueEntry(props.name)), streaming = useLocked();
    return (
      <div className="oui-toggle-row">
        <div className="oui-toggle-text">
          <span className="oui-toggle-label">{props.label}</span>
          {props.description && <span className="oui-toggle-desc">{props.description}</span>}
        </div>
        <button type="button" className="dswitch" role="switch" aria-checked={on} aria-label={props.label} disabled={streaming} onClick={() => setOn(!on)} />
      </div>
    );
  },
});

const Choice = defineComponent({
  name: "Choice",
  description: "One item to decide on, the suggested option picked first; names are unique",
  props: z.object({ name: z.string(), label: z.string(), options: z.array(z.string()), suggested: z.string().optional(), value: reactive(z.string().optional()) }),
  component: ({ props }) => {
    const group = useContext(TabLabelContext), locked = useLocked();
    const suggested = props.suggested !== undefined && props.options.includes(props.suggested) ? props.suggested : null;
    const narrow = (value: unknown) => { const text = asText(value); return text !== null && props.options.includes(text) ? text : null; };
    const [picked, pick] = useField(props.name, props.value, narrow, suggested ?? props.options[0] ?? "", value => ({ kind: "choice", group, label: props.label, picked: value }));
    const chips = useRef<(HTMLButtonElement | null)[]>([]);

    // Arrow keys move the pick along the options, as in any radio group.
    const step = (event: KeyboardEvent, index: number) => {
      const last = props.options.length - 1;
      const to = event.key === "ArrowRight" || event.key === "ArrowDown" ? (index >= last ? 0 : index + 1)
        : event.key === "ArrowLeft" || event.key === "ArrowUp" ? (index <= 0 ? last : index - 1)
        : event.key === "Home" ? 0 : event.key === "End" ? last : null;
      const option = to === null ? undefined : props.options[to];
      if (to === null || option === undefined) return;
      event.preventDefault();
      pick(option);
      chips.current[to]?.focus();
    };

    return (
      <div className="oui-choice">
        <span className="oui-choice-label">{props.label}</span>
        <div className="oui-chips" role="radiogroup" aria-label={props.label}>
          {props.options.map((option, index) => (
            <button
              type="button"
              key={option}
              ref={chip => { chips.current[index] = chip; }}
              role="radio"
              className={`oui-chip${option === suggested ? " suggested" : ""}`}
              aria-checked={option === picked}
              aria-label={option === suggested ? `${option} (suggested)` : option}
              title={option === suggested ? "Suggested" : undefined}
              tabIndex={option === picked ? 0 : -1}
              disabled={locked}
              onClick={() => pick(option)}
              onKeyDown={event => step(event, index)}
            >
              {option}
            </button>
          ))}
        </div>
      </div>
    );
  },
});

// ---------- The library and its prompt ----------

export const thingyLibrary = createLibrary({
  id: "thingy",
  root: "Stack",
  components: [Stack, Grid, Split, Section, Card, Divider, Tabs, Tab, Heading, Text, ImageView, Badge, Callout, Stat, List, Row, ProductRow, KV, Cards, ProductCard, PlaceCard, MediaCard, EventCard, Table, BarChart, Bar, LineChart, Line, StockChart, Timeline, TimelineEvent, MapView, Pin, Actions, Button, Link, Form, Input, TextArea, Select, Toggle, Choice],
});
