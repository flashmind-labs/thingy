// The points an OpenUI `LineChart` is given, read into what the chart plot draws.
import type { Chart, ChartPoint } from "../chat/charts.ts";

/// A `Line` as the block or a query gives it: its points are not checked yet.
export interface RawLine { name: string; points: readonly unknown[] }

const DATE_ONLY = /^\d{4}-\d{2}-\d{2}$/;

/// A time in Unix milliseconds, from milliseconds or an ISO date. A date without
/// an hour is that day where the reader is, not midnight in UTC.
function timeOf(raw: unknown): number | null {
  const ms = typeof raw === "string" ? Date.parse(DATE_ONLY.test(raw) ? `${raw}T00:00` : raw) : raw;
  return typeof ms === "number" && Number.isFinite(ms) ? ms : null;
}

function timedPoint(raw: unknown): ChartPoint | null {
  if (typeof raw !== "object" || raw === null || !("time" in raw) || !("value" in raw)) return null;
  const x = timeOf(raw.time), y = raw.value;
  return x !== null && typeof y === "number" && Number.isFinite(y) ? { x, y } : null;
}

/// The axis and series of `lines`: over time when any point carries one, else over
/// `labels` in order. A point that cannot be read is left out. Null when none can.
export function linePlot(lines: readonly RawLine[], labels: readonly string[]): Pick<Chart, "x" | "categories" | "series"> | null {
  const timed = lines.map(line => ({
    name: line.name,
    points: line.points.map(timedPoint).filter(point => point !== null).sort((a, b) => a.x - b.x),
  }));
  if (timed.some(line => line.points.length)) return { x: "time", categories: [], series: timed };

  const counted = lines.map(line => ({
    name: line.name,
    points: line.points.flatMap((y, x): ChartPoint[] => typeof y === "number" && Number.isFinite(y) ? [{ x, y }] : []),
  }));
  if (!counted.some(line => line.points.length)) return null;

  const count = Math.max(...lines.map(line => line.points.length));
  return { x: "category", categories: Array.from({ length: count }, (_, index) => labels[index] ?? String(index + 1)), series: counted };
}
