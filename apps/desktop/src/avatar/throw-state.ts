// Throwing the avatar: a drag let go with speed keeps going, slows down, bounces softly off the screen's edges and
// settles, sticking to an edge it stops near. Everything is the robot's centre in physical pixels, on screens' work
// areas (the menu bar and the Dock left out). The native side sends the drag's last moves (`Thrown`); the page steps
// a `Flight` every frame and moves the window there.

import { z } from "zod/v4";

export interface Point { x: number; y: number }

/// A move of the drag: where the robot was, `ms` before the drag was let go (zero or less).
export interface Sample extends Point { ms: number }

export interface Area { x: number; y: number; width: number; height: number }

/// A screen's work area and its scale.
export interface Screen { area: Area; scale: number }

/// What the native side sends when a drag is let go: its last moves, the screens, and the robot's square and its
/// gap to the screen's edge, in logical pixels.
export interface Thrown { samples: Sample[]; screens: Screen[]; cell: number; margin: number }

/// A throw under way: flying while it is fast, then settling into its last spot, then done.
export interface Flight {
  at: Point;
  /// Speed in physical pixels a second.
  v: Point;
  phase: "flying" | "settling" | "done";
  /// Where it settles, once it is settling.
  to: Point | null;
  screens: Screen[];
  cell: number;
  margin: number;
}

/// Only the moves this long before the last one count for the speed.
export const VELOCITY_MS = 80;
/// A drag held still this long before it is let go is not thrown.
const STALE_MS = 70;
/// How fast the speed fades: it keeps exp(-FRICTION * seconds) of itself.
const FRICTION = 4.5;
/// How much of its speed a bounce keeps.
const BOUNCE = 0.45;
/// Slower than this, in logical pixels a second, a let go is not a throw, and a throw stops flying.
const MIN_THROW = 200;
const STOP = 30;
/// The fastest throw, in logical pixels a second.
const MAX_SPEED = 5000;
/// How near an edge, in logical pixels past its usual gap, a robot that stops sticks to it.
export const SNAP = 40;
/// How fast it eases into its last spot: it closes 1 - exp(-SETTLE * seconds) of the way.
const SETTLE = 14;
/// Closer than this, in physical pixels, it is there.
const THERE = 0.5;

/// A throw from the drag's last moves, or null for no samples.
export function launch(thrown: Thrown): Flight | null {
  const last = newest(thrown.samples);
  if (!last || thrown.screens.length === 0) return null;
  const at = { x: last.x, y: last.y };
  const scale = screenFor(at, thrown.screens).scale;
  let v = velocity(thrown.samples);
  const speed = Math.hypot(v.x, v.y);

  if (speed < MIN_THROW * scale) v = { x: 0, y: 0 };
  else if (speed > MAX_SPEED * scale) v = { x: v.x * MAX_SPEED * scale / speed, y: v.y * MAX_SPEED * scale / speed };

  const flight: Flight = { at, v, phase: "flying", to: null, screens: thrown.screens, cell: thrown.cell, margin: thrown.margin };
  return v.x === 0 && v.y === 0 ? settling(flight) : flight;
}

/// The drag's speed when it was let go, in physical pixels a second, from its moves over the last `VELOCITY_MS`.
/// Zero when it was held still before being let go.
export function velocity(samples: readonly Sample[]): Point {
  const last = newest(samples);
  if (!last || last.ms < -STALE_MS) return { x: 0, y: 0 };
  const recent = samples.filter(s => s.ms >= last.ms - VELOCITY_MS && s.ms < last.ms);
  // One move in the window: the one before it still says where it came from.
  const before = samples.filter(s => s.ms < last.ms);
  const first = recent.length > 0 ? recent.reduce((a, b) => a.ms <= b.ms ? a : b) : newest(before);
  if (!first) return { x: 0, y: 0 };
  const seconds = (last.ms - first.ms) / 1000;
  if (seconds <= 0) return { x: 0, y: 0 };
  return { x: (last.x - first.x) / seconds, y: (last.y - first.y) / seconds };
}

/// The flight `seconds` later.
export function advance(flight: Flight, seconds: number): Flight {
  const dt = Math.min(Math.max(seconds, 0), 0.05);

  switch (flight.phase) {
    case "done": return flight;
    case "settling": return ease(flight, dt);
    case "flying": {
      const next = fly(flight, dt);
      const scale = screenFor(next.at, next.screens).scale;
      return Math.hypot(next.v.x, next.v.y) < STOP * scale ? settling(next) : next;
    }
  }
}

/// One step of flying: friction, then a move, bouncing off an edge with no screen past it.
export function fly(flight: Flight, dt: number): Flight {
  const keep = Math.exp(-FRICTION * dt);
  const v = { x: flight.v.x * keep, y: flight.v.y * keep };
  const at = { x: flight.at.x + v.x * dt, y: flight.at.y + v.y * dt };
  const { area, scale } = screenFor(flight.at, flight.screens);
  const half = flight.cell / 2 * scale;
  const x = bounce(at.x, v.x, area.x + half, area.x + area.width - half, beyond => onScreen({ x: beyond ? area.x + area.width : area.x - 1, y: at.y }, flight.screens));
  const y = bounce(at.y, v.y, area.y + half, area.y + area.height - half, beyond => onScreen({ x: at.x, y: beyond ? area.y + area.height : area.y - 1 }, flight.screens));
  return { ...flight, at: { x: x.at, y: y.at }, v: { x: x.v, y: y.v } };
}

/// Where a robot that stops at `at` settles: inside the work area of the screen it is on, stuck to an edge it is
/// within `SNAP` of.
export function rest(at: Point, screens: readonly Screen[], cell: number, margin: number): Point {
  const { area, scale } = screenFor(at, screens);
  const half = cell / 2 * scale;
  const inset = (margin + cell / 2) * scale;
  const snap = SNAP * scale;
  const axis = (v: number, start: number, span: number) => {
    const lo = start + inset;
    const hi = start + span - inset;
    const kept = Math.min(Math.max(v, start + half), start + span - half);
    if (kept - lo < snap) return lo;
    if (hi - kept < snap) return hi;
    return kept;
  };
  return { x: axis(at.x, area.x, area.width), y: axis(at.y, area.y, area.height) };
}

/// The screen holding `at`, or the nearest one.
export function screenFor(at: Point, screens: readonly Screen[]): Screen {
  const on = screens.find(s => contains(s.area, at));
  if (on) return on;
  const away = (s: Screen) => Math.hypot(at.x - Math.min(Math.max(at.x, s.area.x), s.area.x + s.area.width), at.y - Math.min(Math.max(at.y, s.area.y), s.area.y + s.area.height));
  return screens.reduce((a, b) => away(a) <= away(b) ? a : b);
}

function settling(flight: Flight): Flight {
  return { ...flight, v: { x: 0, y: 0 }, phase: "settling", to: rest(flight.at, flight.screens, flight.cell, flight.margin) };
}

function ease(flight: Flight, dt: number): Flight {
  const to = flight.to ?? rest(flight.at, flight.screens, flight.cell, flight.margin);
  const k = 1 - Math.exp(-SETTLE * dt);
  const at = { x: flight.at.x + (to.x - flight.at.x) * k, y: flight.at.y + (to.y - flight.at.y) * k };
  if (Math.hypot(to.x - at.x, to.y - at.y) < THERE) return { ...flight, at: to, to, phase: "done" };
  return { ...flight, at, to };
}

/// `at` on one axis between `lo` and `hi`, its speed turned round and softened where it went past one. Past an
/// edge with another screen beyond it (`open(true)` for the high edge), it carries on.
function bounce(at: number, v: number, lo: number, hi: number, open: (high: boolean) => boolean): { at: number; v: number } {
  if (at < lo && v < 0 && !open(false)) return { at: lo + Math.min(lo - at, hi - lo) * BOUNCE, v: -v * BOUNCE };
  if (at > hi && v > 0 && !open(true)) return { at: hi - Math.min(at - hi, hi - lo) * BOUNCE, v: -v * BOUNCE };
  return { at, v };
}

function onScreen(at: Point, screens: readonly Screen[]): boolean {
  return screens.some(s => contains(s.area, at));
}

function contains(area: Area, at: Point): boolean {
  return at.x >= area.x && at.x < area.x + area.width && at.y >= area.y && at.y < area.y + area.height;
}

function newest(samples: readonly Sample[]): Sample | null {
  return samples.length === 0 ? null : samples.reduce((a, b) => a.ms >= b.ms ? a : b);
}

const finite = z.number().refine(Number.isFinite);
const THROWN = z.object({
  samples: z.array(z.object({ ms: finite, x: finite, y: finite })),
  screens: z.array(z.object({ area: z.object({ x: finite, y: finite, width: finite, height: finite }), scale: finite.refine(s => s > 0) })),
  cell: finite,
  margin: finite,
});

/// `payload` as `Thrown`, or null when it is not one.
export function readThrown(payload: unknown): Thrown | null {
  const read = THROWN.safeParse(payload);
  return read.success ? read.data : null;
}
