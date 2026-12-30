import { useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { axisStep, chartTitle, groupSpans, spanGroup, spanMinutes, tokens, type Period, type UsageLine } from "./usage-state.ts";

const HEIGHT = 240, LEFT = 46, RIGHT = 8, TOP = 8, BOTTOM = 24;
const TIP_WIDTH = 210;
/// Least room between two drawn points, and between two labels under the chart.
const POINT_GAP = 3, LABEL_WIDTH = 62;

/// The color of a line and its row, which `.us` names.
export const usageColor = (color: number | null) => ({ "--us": `var(--us-${color ?? "rest"})` }) as CSSProperties;

const hour = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric" });
const halfHour = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const day = (at: number) => new Date(at).toLocaleDateString([], { day: "numeric", month: "short" });
const weekday = (at: number) => new Date(at).toLocaleDateString([], { weekday: "short", day: "numeric" });

function spanName(minutes: number, starts: number[], at: number): string {
  const start = starts[at] ?? 0;
  if (minutes >= 24 * 60) return weekday(start);
  if (minutes < 60) return `${weekday(start)}, ${halfHour(start)}`;
  if (minutes === 60) return `${weekday(start)}, ${hour(start)}`;
  const end = start + minutes * 60_000;
  return `${weekday(start)}, ${hour(start)} to ${hour(end)}`;
}

/// The spans to name under the chart: whole hours in a day, or each midnight in a week or month.
function labelled(period: Period, minutes: number, starts: number[], width: number): number[] {
  const threshold = Math.max(1, Math.ceil(minutes / 60));
  const spans = starts.map((_, i) => i).filter(i => {
    const date = new Date(starts[i] ?? 0);
    if (period === "day") return date.getMinutes() === 0;
    return date.getHours() < threshold && date.getMinutes() === 0;
  });
  const minStep = period === "day" ? Math.max(1, Math.round(4 * 60 / Math.max(60, minutes))) : 1;
  const every = Math.max(minStep, Math.ceil(spans.length * LABEL_WIDTH / width));
  return spans.filter((_, i) => i % every === 0);
}

/// A smooth line through `ys`, `gap` apart from `left` on. It never goes past the two points it
/// runs between (Fritsch and Carlson's monotone cubic), so it shows no use that was not there.
function curve(ys: number[], left: number, gap: number): string {
  const slopes = ys.slice(1).map((y, i) => y - (ys[i] ?? 0));
  const bend = ys.map((_, i) => {
    const before = slopes[i - 1] ?? 0, after = slopes[i] ?? 0;
    return before * after <= 0 ? 0 : 2 * before * after / (before + after);
  });
  const at = (n: number) => n.toFixed(1);
  return ys.map((y, i) => {
    const x = left + gap * i;
    return i === 0
      ? `M${at(x)} ${at(y)}`
      : `C${at(x - gap * 2 / 3)} ${at((ys[i - 1] ?? 0) + (bend[i - 1] ?? 0) / 3)} ${at(x - gap / 3)} ${at(y - (bend[i] ?? 0) / 3)} ${at(x)} ${at(y)}`;
  }).join("");
}

/// Tokens over time, a smooth line for each of `lines` over a fading field of dots.
/// Pointing at it, or the arrow keys, reads a time span.
export function UsageChart({ period, starts: rawStarts, lines: rawLines }: { period: Period; starts: number[]; lines: UsageLine[] }) {
  const host = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(640);
  const [picked, setPicked] = useState<number | null>(null);
  const id = useId();

  useLayoutEffect(() => {
    const node = host.current;
    if (!node) return;
    const measure = () => setWidth(node.clientWidth || 640);
    const observer = new ResizeObserver(measure);
    measure();
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  const plotWidth = Math.max(1, width - LEFT - RIGHT), tall = HEIGHT - TOP - BOTTOM, floor = TOP + tall;
  const group = spanGroup(period, rawStarts.length, Math.max(2, Math.floor(plotWidth / POINT_GAP)));
  const minutes = spanMinutes(period) * group;
  const title = chartTitle(minutes);
  const { starts, lines } = groupSpans(rawStarts, rawLines, group);
  const last = Math.max(0, starts.length - 1), gap = last > 0 ? plotWidth / last : 0;
  const top = Math.max(1, ...lines.flatMap(line => line.tokens));
  const step = axisStep(top), ticks = Array.from({ length: Math.ceil(top / step) + 1 }, (_, i) => i * step);
  const X = (i: number) => LEFT + gap * i;
  const Y = (count: number) => floor - count / (ticks.at(-1) ?? 1) * tall;
  // The largest line is drawn last, on top.
  const drawn = lines.map((line, i) => ({ line, key: `${id}-${i}`, d: curve(line.tokens.map(Y), LEFT, gap) })).reverse();
  const at = picked === null ? null : Math.min(picked, last);

  const point = (event: PointerEvent<HTMLDivElement>) => {
    const x = event.clientX - event.currentTarget.getBoundingClientRect().left - LEFT;
    setPicked(Math.max(0, Math.min(last, Math.round(x / plotWidth * last))));
  };
  const key = (event: KeyboardEvent) => {
    const by = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
    if (by === 0) return;
    event.preventDefault();
    setPicked(at === null ? last : Math.max(0, Math.min(last, at + by)));
  };

  return <>
    <h4 className="us-h">{title}</h4>
    <ul className="us-key" aria-label="Lines">
      {lines.map((line, i) => <li key={i} style={usageColor(line.color)}><i /><span>{line.name}</span></li>)}
    </ul>
    <div ref={host} className="us-plot" role="group" aria-label={title} tabIndex={0}
      onPointerMove={point} onPointerDown={point} onPointerLeave={() => setPicked(null)} onKeyDown={key} onBlur={() => setPicked(null)}>
      <svg width={width} height={HEIGHT} aria-hidden="true">
        <defs>
          <linearGradient id={`${id}fade`} gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={TOP} y2={floor}>
            <stop offset="0" stopColor="#fff" stopOpacity=".9" />
            <stop offset="1" stopColor="#fff" stopOpacity=".15" />
          </linearGradient>
          <mask id={`${id}mask`} maskUnits="userSpaceOnUse" x={LEFT} y={TOP} width={plotWidth} height={tall}>
            <rect x={LEFT} y={TOP} width={plotWidth} height={tall} fill={`url(#${id}fade)`} />
          </mask>
          {drawn.map(({ line, key }) => <pattern key={key} id={key} width="4" height="4" patternUnits="userSpaceOnUse" style={usageColor(line.color)}>
            <circle cx="2" cy="2" r=".75" fill="var(--us)" opacity=".55" />
          </pattern>)}
        </defs>
        {ticks.map(tick => <g key={tick}>
          <line className={tick === 0 ? "us-base" : "us-grid"} x1={LEFT} x2={width - RIGHT} y1={Y(tick)} y2={Y(tick)} />
          <text x={LEFT - 8} y={Y(tick) + 4} textAnchor="end">{tokens(tick)}</text>
        </g>)}
        {labelled(period, minutes, starts, plotWidth).map(i => <text key={i} x={X(i)} y={HEIGHT - 5} textAnchor={i === 0 ? "start" : i === last ? "end" : "middle"}>
          {period === "day" ? hour(starts[i] ?? 0) : period === "week" ? weekday(starts[i] ?? 0) : day(starts[i] ?? 0)}
        </text>)}
        <g mask={`url(#${id}mask)`}>
          {last > 0 && drawn.map(({ key, d }) => <path key={key} d={`${d}L${X(last).toFixed(1)} ${floor}L${LEFT} ${floor}Z`} fill={`url(#${key})`} />)}
        </g>
        {drawn.map(({ line, key, d }) => <path key={key} className="us-line" style={usageColor(line.color)} d={d} />)}
        {at !== null && <>
          <line className="us-cross" x1={X(at)} x2={X(at)} y1={TOP} y2={floor} />
          {drawn.map(({ line, key }) => <circle key={key} className="us-dot" style={usageColor(line.color)} cx={X(at)} cy={Y(line.tokens[at] ?? 0)} r="4" />)}
        </>}
      </svg>
      {at !== null && <div className="us-tip" role="status" style={{ left: X(at) + 12 + TIP_WIDTH > width ? Math.max(0, X(at) - 12 - TIP_WIDTH) : X(at) + 12 }}>
        <header>{spanName(minutes, starts, at)}<b>{tokens(lines.reduce((sum, line) => sum + (line.tokens[at] ?? 0), 0))}</b></header>
        <ul>{lines.map((line, i) => <li key={i} style={usageColor(line.color)}><i /><span>{line.name}</span><b>{tokens(line.tokens[at] ?? 0)}</b></li>)}</ul>
      </div>}
    </div>
  </>;
}
