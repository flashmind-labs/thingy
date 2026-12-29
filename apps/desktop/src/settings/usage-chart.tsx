import { useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { axisStep, tokens, type Period, type UsageLine } from "./usage-state.ts";

const HEIGHT = 240, LEFT = 46, RIGHT = 8, TOP = 8, BOTTOM = 24;
const TIP_WIDTH = 210;
/// Pixels a label under the chart needs.
const LABEL_WIDTH = 62;

/// The color of a line and its row, which `.us` names.
export const usageColor = (color: number | null) => ({ "--us": `var(--us-${color ?? "rest"})` }) as CSSProperties;

const hour = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric" });
const day = (at: number) => new Date(at).toLocaleDateString([], { day: "numeric", month: "short" });
const weekday = (at: number) => new Date(at).toLocaleDateString([], { weekday: "short", day: "numeric" });

function spanName(period: Period, starts: number[], at: number): string {
  const start = starts[at] ?? 0;
  if (period === "month") return weekday(start);
  return `${weekday(start)}, ${hour(start)}`;
}

/// The spans to name under the chart: every few hours, each midnight of a week, or every few days.
function labelled(period: Period, starts: number[], width: number): number[] {
  const spans = starts.map((_, i) => i).filter(i => period !== "week" || new Date(starts[i] ?? 0).getHours() < 3);
  const every = Math.max(period === "day" ? 4 : 1, Math.ceil(spans.length * LABEL_WIDTH / width));
  return spans.filter((_, i) => i % every === 0);
}

/// Tokens over time, a line for each of `lines`. Pointing at it, or the arrow keys, reads a time span.
export function UsageChart({ period, starts, lines, label }: { period: Period; starts: number[]; lines: UsageLine[]; label: string }) {
  const host = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(640);
  const [picked, setPicked] = useState<number | null>(null);
  const dots = useId();

  useLayoutEffect(() => {
    const node = host.current;
    if (!node) return;
    const measure = () => setWidth(node.clientWidth || 640);
    const observer = new ResizeObserver(measure);
    measure();
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  const last = starts.length - 1, plotWidth = Math.max(1, width - LEFT - RIGHT), floor = HEIGHT - BOTTOM;
  const top = Math.max(1, ...lines.flatMap(line => line.tokens));
  const step = axisStep(top), ticks = Array.from({ length: Math.ceil(top / step) + 1 }, (_, i) => i * step);
  const X = (i: number) => LEFT + (last > 0 ? i / last : 0) * plotWidth;
  const Y = (count: number) => floor - count / (ticks.at(-1) ?? 1) * (floor - TOP);
  const path = (line: UsageLine) => line.tokens.map((count, i) => `${i ? "L" : "M"}${X(i).toFixed(1)},${Y(count).toFixed(1)}`).join("");
  // The largest line is drawn last, on top.
  const drawn = lines.map((line, i) => ({ line, id: `${dots}-${i}` })).reverse();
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

  return <div ref={host} className="us-plot" role="group" aria-label={label} tabIndex={0}
    onPointerMove={point} onPointerDown={point} onPointerLeave={() => setPicked(null)} onKeyDown={key} onBlur={() => setPicked(null)}>
    <svg width={width} height={HEIGHT} aria-hidden="true">
      <defs>{drawn.map(({ line, id }) => <pattern key={id} id={id} width="4" height="4" patternUnits="userSpaceOnUse" style={usageColor(line.color)}>
        <circle cx="2" cy="2" r=".7" fill="var(--us)" opacity=".45" />
      </pattern>)}</defs>
      {ticks.map(tick => <g key={tick}>
        <line className={tick === 0 ? "us-base" : "us-grid"} x1={LEFT} x2={width - RIGHT} y1={Y(tick)} y2={Y(tick)} />
        <text x={LEFT - 8} y={Y(tick) + 4} textAnchor="end">{tokens(tick)}</text>
      </g>)}
      {labelled(period, starts, plotWidth).map(i => <text key={i} x={X(i)} y={HEIGHT - 5} textAnchor={i === 0 ? "start" : i === last ? "end" : "middle"}>
        {period === "day" ? hour(starts[i] ?? 0) : period === "week" ? weekday(starts[i] ?? 0) : day(starts[i] ?? 0)}
      </text>)}
      {drawn.map(({ line, id }) => <path key={id} d={`${path(line)}L${X(last)},${floor}L${X(0)},${floor}Z`} fill={`url(#${id})`} />)}
      {drawn.map(({ line, id }) => <path key={id} className="us-line" style={usageColor(line.color)} d={path(line)} />)}
      {at !== null && <>
        <line className="us-cross" x1={X(at)} x2={X(at)} y1={TOP} y2={floor} />
        {drawn.map(({ line, id }) => <circle key={id} className="us-dot" style={usageColor(line.color)} cx={X(at)} cy={Y(line.tokens[at] ?? 0)} r="4" />)}
      </>}
    </svg>
    {at !== null && <div className="us-tip" role="status" style={{ left: X(at) + 12 + TIP_WIDTH > width ? Math.max(0, X(at) - 12 - TIP_WIDTH) : X(at) + 12 }}>
      <header>{spanName(period, starts, at)}<b>{tokens(lines.reduce((sum, line) => sum + (line.tokens[at] ?? 0), 0))}</b></header>
      <ul>{lines.map((line, i) => <li key={i} style={usageColor(line.color)}><i /><span>{line.name}</span><b>{tokens(line.tokens[at] ?? 0)}</b></li>)}</ul>
    </div>}
  </div>;
}
