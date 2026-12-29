
// ---------- Charts ----------

export interface ChartPoint {
  x: number;
  y: number;
}

/// The quote a stock chart is drawn for (StockInfo).
export interface StockInfo {
  symbol: string;
  name: string;
  exchange: string;
  currency: string;
  range: string;
  last: number;
  previous: number;
}

/// A chart under a reply (Chart), from a tool result or `stock_chart`.
export interface Chart {
  title: string;
  kind: "line" | "area" | "bar";
  /// A time in Unix milliseconds, or an index into `categories`.
  x: "time" | "category";
  categories: string[];
  /// Such as "USD" or "%"; empty when unknown.
  unit: string;
  series: { name: string; points: ChartPoint[] }[];
  stock: StockInfo | null;
  source: string;
}

/// The stock charts of several symbols as one, each line its change over the range in percent.
export function compareStocks(charts: readonly Chart[]): Chart | null {
  const first = charts[0];
  if (!first || charts.length === 1) return first ?? null;

  const series = charts.flatMap(chart => chart.series).map(({ name, points }) => {
    const base = points[0]?.y ?? 0;
    return { name, points: base ? points.map(({ x, y }) => ({ x, y: (y / base - 1) * 100 })) : [] };
  });

  return { ...first, title: `${series.map(({ name }) => name).join(" vs ")}${first.stock ? ` (${first.stock.range})` : ""}`, kind: "line", unit: "%", series };
}

/// Chart dimensions and colors shared with the React plot.
export const CHART_COLORS = ["#3B9B7A", "#F07A6A", "#8FB3E8", "#E8C46A"];
/// The color of a chart's series; the colors repeat after the last one.
export const chartColor = (index: number): string => CHART_COLORS[index % CHART_COLORS.length] ?? "currentColor";
export const CHART_RANGES = [["1d", "1D"], ["5d", "5D"], ["1mo", "1M"], ["6mo", "6M"], ["ytd", "YTD"], ["1y", "1Y"], ["5y", "5Y"], ["max", "Max"]];
export const CHART_H = 150, CHART_PAD = { top: 8, right: 52, bottom: 20 };
export const CHART_LABEL_LINE_H = 13;

const NICE_FACTORS = [0.5, 1, 2, 2.5, 5, 10];
const LABEL_GAP = 6;
const MIN_WRAP_SLOT = 48;
const MAX_LABEL_LINES = 2;

export type TextMeasure = (text: string) => number;

export interface CategoryLabel {
  index: number;
  x: number;
  lines: string[];
}

export interface CategoryAxisLayout {
  labels: CategoryLabel[];
  lineCount: number;
  extraBottom: number;
}

const defaultMeasure: TextMeasure = text => text.length * 6.2;

/// A value in the chart's unit: a currency code as money, % with its sign,
/// anything else after the number.
export function chartValue(chart: { unit: string }, v: number, signed = false, digits: number | null = null) {
  const unit = chart.unit;
  const sign = signed && v > 0 ? "+" : "";
  const most = digits ?? (Math.abs(v) < 1000 ? 2 : 0);
  const fixed = { minimumFractionDigits: digits ?? 0, maximumFractionDigits: most };
  if (unit === "%") return sign + new Intl.NumberFormat(undefined, fixed).format(v) + "%";

  if (/^[A-Z]{3}$/.test(unit)) {
    try {
      return sign + new Intl.NumberFormat(undefined, { style: "currency", currency: unit, ...fixed, ...(digits == null && Math.abs(v) < 1000 ? { minimumFractionDigits: 2 } : {}) }).format(v);
    } catch {}
  }

  return sign + new Intl.NumberFormat(undefined, fixed).format(v) + (unit ? " " + unit : "");
}

/// Round values between `lo` and `hi` for the value axis, targeting `n + 1` ticks.
export function niceTicks(lo: number, hi: number, n: number) {
  const span = hi - lo;
  if (!(span > 0)) return { ticks: [lo], digits: 0 };

  const raw = span / n;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const target = n + 1;

  let best: { ticks: number[]; digits: number; score: number } | null = null;

  for (const factor of NICE_FACTORS) {
    const step = factor * mag;
    const ticks: number[] = [];

    for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) {
      ticks.push(Math.abs(v) < step * 1e-9 ? 0 : v);
    }

    if (ticks.length === 0) continue;

    const baseDigits = Math.max(0, -Math.floor(Math.log10(step) + 1e-9));
    const digits = factor === 2.5 ? Math.max(baseDigits, -Math.floor(Math.log10(mag) + 1e-9) + 1) : baseDigits;
    const tooFew = ticks.length < 3 ? 100 : 0;
    const score = tooFew + Math.abs(ticks.length - target);

    if (!best || score < best.score || (score === best.score && ticks.length < best.ticks.length)) {
      best = { ticks, digits, score };
    }
  }

  if (best) return { ticks: best.ticks, digits: best.digits };
  return { ticks: [lo, hi], digits: 0 };
}

/// Truncate a single line with an ellipsis so it fits inside `maxW`.
function truncateLine(text: string, maxW: number, measure: TextMeasure): string {
  if (measure(text) <= maxW) return text;
  if (maxW <= 0) return "";

  const ellipsis = "…";
  if (measure(ellipsis) > maxW) return "";

  let lo = 0;
  let hi = text.length;

  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    const candidate = text.slice(0, mid).trimEnd() + ellipsis;
    if (measure(candidate) <= maxW) lo = mid; else hi = mid - 1;
  }

  return lo === 0 ? ellipsis : text.slice(0, lo).trimEnd() + ellipsis;
}

/// Fit a category label into at most `maxLines` lines, each at most `maxW` wide.
function wrapLabel(text: string, maxW: number, maxLines: number, measure: TextMeasure) {
  const clean = text.trim();
  if (!clean || maxW <= 0) return { lines: [] as string[], width: 0, truncated: clean.length > 0 };

  const fullWidth = measure(clean);
  if (fullWidth <= maxW) return { lines: [clean], width: fullWidth, truncated: false };

  if (maxLines <= 1) {
    const clipped = truncateLine(clean, maxW, measure);
    return { lines: clipped ? [clipped] : [], width: clipped ? measure(clipped) : 0, truncated: true };
  }

  const words = clean.split(/\s+/);
  if (words.length === 1) {
    const clipped = truncateLine(clean, maxW, measure);
    return { lines: clipped ? [clipped] : [], width: clipped ? measure(clipped) : 0, truncated: true };
  }

  let balanced: { lines: [string, string]; width: number } | null = null;

  for (let split = 1; split < words.length; split++) {
    const first = words.slice(0, split).join(" ");
    const second = words.slice(split).join(" ");
    const w1 = measure(first);
    const w2 = measure(second);

    if (w1 <= maxW && w2 <= maxW) {
      const width = Math.max(w1, w2);
      if (!balanced || width < balanced.width) balanced = { lines: [first, second], width };
    }
  }

  if (balanced) return { lines: balanced.lines, width: balanced.width, truncated: false };

  let split = 1;
  while (split + 1 < words.length && measure(words.slice(0, split + 1).join(" ")) <= maxW) {
    split++;
  }

  const first = truncateLine(words.slice(0, split).join(" "), maxW, measure);
  const second = truncateLine(words.slice(split).join(" "), maxW, measure);
  const lines = [first, second].filter(Boolean);
  const width = lines.reduce((max, line) => Math.max(max, measure(line)), 0);

  return { lines, width, truncated: true };
}

/// Lay out category axis labels inside disjoint boxes within `[0, plotW]`.
export function layoutCategoryLabels(
  categories: string[],
  bar: boolean,
  plotW: number,
  X: (x: number) => number,
  measure: TextMeasure = defaultMeasure,
): CategoryAxisLayout {
  const n = categories.length;
  if (n === 0 || plotW <= 0) return { labels: [], lineCount: 1, extraBottom: 0 };

  const build = (every: number, maxLines: number) => {
    const indices: number[] = [];
    for (let i = 0; i < n; i += every) indices.push(i);

    const centers = indices.map(i => X(i));
    const labels: CategoryLabel[] = [];
    let truncated = 0;
    let lineCount = 1;

    for (let k = 0; k < indices.length; k++) {
      const left = k === 0 ? 0 : (centers[k - 1] + centers[k]) / 2 + LABEL_GAP / 2;
      const right = k === indices.length - 1 ? plotW : (centers[k] + centers[k + 1]) / 2 - LABEL_GAP / 2;
      const maxW = Math.max(0, right - left);
      const wrapped = wrapLabel(categories[indices[k]], maxW, maxLines, measure);

      if (wrapped.truncated) truncated++;
      if (wrapped.lines.length > lineCount) lineCount = wrapped.lines.length;

      const half = wrapped.width / 2;
      const x = Math.max(left + half, Math.min(right - half, centers[k]));
      labels.push({ index: indices[k], x, lines: wrapped.lines });
    }

    return { labels, lineCount, extraBottom: (lineCount - 1) * CHART_LABEL_LINE_H, truncated };
  };

  const singleLine = build(1, 1);
  if (singleLine.truncated === 0) {
    return { labels: singleLine.labels, lineCount: 1, extraBottom: 0 };
  }

  const slot = bar ? plotW / n : (n > 1 ? plotW / (n - 1) : plotW);
  let every = slot >= MIN_WRAP_SLOT ? 1 : Math.max(1, Math.ceil(MIN_WRAP_SLOT / Math.max(1, slot)));
  let layout = build(every, MAX_LABEL_LINES);

  if (every === 1 && n > 8 && layout.truncated > n / 2) {
    every = Math.max(2, Math.ceil((MIN_WRAP_SLOT * 1.5) / Math.max(1, slot)));
    layout = build(every, MAX_LABEL_LINES);
  }

  return { labels: layout.labels, lineCount: layout.lineCount, extraBottom: layout.extraBottom };
}

/// An axis label for time `ms`, as fine as the chart's span needs.
export function chartTime(ms: number, span: number, full = false) {
  const d = new Date(ms);
  if (span < 2 * 86400e3) return d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }) + (full ? ", " + d.toLocaleDateString(undefined, { day: "numeric", month: "short" }) : "");
  if (span < 400 * 86400e3) return d.toLocaleDateString(undefined, { day: "numeric", month: "short", ...(full ? { year: "numeric" } : {}) });
  return d.toLocaleDateString(undefined, { month: "short", year: "numeric", ...(full ? { day: "numeric" } : {}) });
}

export const shownSeries = (chart: Chart, off: ReadonlySet<number>) => chart.series.map((s, i) => ({ s, i })).filter(({ i }) => !off.has(i));

/// The plot's geometry: what each axis spans and where a value lands.
export function plotScale(c: Chart, off: ReadonlySet<number>, width: number, measure: TextMeasure = defaultMeasure) {
  const W = width || 600;
  const shown = shownSeries(c, off);
  const xs = c.series.flatMap(s => s.points.map(p => p.x)), ys = shown.flatMap(({ s }) => s.points.map(p => p.y));
  const bar = c.kind === "bar";
  let lo = Math.min(...ys), hi = Math.max(...ys);
  if (bar) { lo = Math.min(0, lo); hi = Math.max(0, hi); }
  if (c.stock && !bar && shown.length === 1 && c.series.length === 1) { lo = Math.min(lo, c.stock.previous); hi = Math.max(hi, c.stock.previous); }
  if (!isFinite(lo)) { lo = 0; hi = 1; }
  const pad = (hi - lo) * .06 || Math.abs(hi) * .05 || 1;
  if (!bar) { lo -= pad; hi += pad; } else hi += pad;

  const { ticks, digits } = niceTicks(lo, hi, 3);
  const maxTickW = ticks.reduce((max, v) => Math.max(max, measure(chartValue(c, v, false, digits))), 0);
  const rightPad = Math.max(40, Math.min(Math.floor(W * 0.35), Math.ceil(maxTickW) + 14));

  const x0 = bar ? -.5 : Math.min(...xs), x1 = bar ? Math.max(1, c.categories.length) - .5 : Math.max(...xs);
  const plotW = Math.max(1, W - rightPad), plotH = CHART_H - CHART_PAD.bottom;
  const X = (x: number) => (x1 === x0 ? plotW / 2 : (x - x0) / (x1 - x0) * plotW);
  const Y = (y: number) => CHART_PAD.top + (1 - (y - lo) / (hi - lo)) * (plotH - CHART_PAD.top);

  const categoryAxis = c.x === "category"
    ? layoutCategoryLabels(c.categories, bar, plotW, X, measure)
    : { labels: [], lineCount: 1, extraBottom: 0 };
  const H = CHART_H + categoryAxis.extraBottom;

  return {
    W, H, plotW, plotH, lo, hi, x0, x1, span: x1 - x0,
    ticks, digits, categoryAxis,
    X, Y,
  };
}

/// The point of `points` nearest to `x`, by binary search on sorted x.
export function nearest(points: ChartPoint[], x: number) {
  let a = 0, b = points.length - 1;
  while (b - a > 1) { const m = (a + b) >> 1; points[m].x < x ? a = m : b = m; }
  return Math.abs(points[a].x - x) <= Math.abs(points[b].x - x) ? points[a] : points[b];
}
