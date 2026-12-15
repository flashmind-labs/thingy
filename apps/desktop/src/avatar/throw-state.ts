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

type Landing = { phase: "settling" | "done"; to: Point; rate: number };

/// A throw glides until it slows enough to choose a landing spot.
export type Flight = {
  at: Point;
  /// Speed in physical pixels a second.
  v: Point;
  screens: Screen[];
  cell: number;
  margin: number;
} & ({ phase: "flying"; to: null } | Landing);

export const VELOCITY_MS = 80;
const STALE_MS = 60;
// Speeds are in logical pixels per second. A 3600 px/s flick coasts 1125 px.
const MIN_THROW = 150;
const MAX_SPEED = 4600;
const FRICTION = 3.2;
const BOUNCE = 0.4;
const STOP = 36;
export const SNAP = 40;
const SNAP_RATE = 16;

/// A throw from the drag's last moves, or null for no samples.
export function launch(thrown: Thrown): Flight | null {
  const last = newest(thrown.samples);
  if (!last || thrown.screens.length === 0) return null;
  const at = { x: last.x, y: last.y };
  const scale = screenFor(at, thrown.screens).scale;
  let v = velocity(thrown.samples, scale);
  const speed = Math.hypot(v.x, v.y);

  if (speed < MIN_THROW * scale) v = { x: 0, y: 0 };
  else if (speed > MAX_SPEED * scale) v = { x: v.x * MAX_SPEED * scale / speed, y: v.y * MAX_SPEED * scale / speed };

  const flight: Flight = { at, v, phase: "flying", to: null, screens: thrown.screens, cell: thrown.cell, margin: thrown.margin };
  return v.x === 0 && v.y === 0 ? settling(flight) : flight;
}

/// Fit a line to each coordinate. Weight each observation by the time it
/// represents so a burst of closely spaced events cannot dominate the fit.
export function velocity(samples: readonly Sample[], scale = 1): Point {
  const still = { x: 0, y: 0 };
  const moves = [...samples].sort((a, b) => a.ms - b.ms);
  const last = moves.at(-1);

  if (!last || last.ms < -STALE_MS) return still;

  // A stationary pointer can still report a pixel or two of jitter.
  for (let i = moves.length - 2; i >= 0; i--) {
    const move = moves[i];

    if (Math.hypot(last.x - move.x, last.y - move.y) > 2 * scale) break;
    if (move.ms < -STALE_MS) return still;
  }

  const recent = moves.filter(move => move.ms >= last.ms - VELOCITY_MS);

  // Sparse native events may leave just the final move in the window.
  if (recent.length === 1 && moves.length > 1) recent.unshift(moves[moves.length - 2]);

  const span = last.ms - recent[0].ms;
  if (span < 5) return still;

  // With trapezoidal weights the mean time is the midpoint of the interval.
  const middle = last.ms - span / 2;
  let tx = 0, ty = 0, tt = 0;

  for (const [i, move] of recent.entries()) {
    const weight = (recent[i + 1] ?? move).ms - (recent[i - 1] ?? move).ms;
    const t = move.ms - middle;
    tx += weight * t * (move.x - last.x);
    ty += weight * t * (move.y - last.y);
    tt += weight * t * t;
  }

  return { x: 1000 * tx / tt, y: 1000 * ty / tt };
}

/// Keep screen crossings and impacts local even after a delayed frame.
export function advance(flight: Flight, seconds: number): Flight {
  let next = flight;
  let remaining = seconds;

  while (remaining > 0 && next.phase === "flying") {
    const speed = Math.hypot(next.v.x, next.v.y);
    const stop = STOP * screenFor(next.at, next.screens).scale;
    const untilStop = Math.log(speed / stop) / FRICTION;

    if (untilStop <= 0) return spring(settling(next), remaining);

    const dt = Math.min(remaining, 1 / 120, untilStop);
    next = fly(next, dt);
    remaining -= dt;

    if (dt === untilStop) next = settling(next);
  }

  return next.phase === "settling" && remaining > 0 ? spring(next, remaining) : next;
}

/// Integrate exponential drag over the frame. Reflect the unused distance
/// after contact by the same factor as the normal velocity.
export function fly(flight: Flight, dt: number): Flight {
  const keep = Math.exp(-FRICTION * dt);
  const travel = -Math.expm1(-FRICTION * dt) / FRICTION;
  const v = { x: flight.v.x * keep, y: flight.v.y * keep };
  const at = { x: flight.at.x + flight.v.x * travel, y: flight.at.y + flight.v.y * travel };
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

function settling(flight: Flight): Flight & Landing {
  const { at, v, screens, cell, margin } = flight;
  // The remaining integral of the glide is v / friction. Pick the snap
  // target once, so crossing the threshold cannot change it mid-spring.
  const projected = { x: at.x + v.x / FRICTION, y: at.y + v.y / FRICTION };
  const to = rest(projected, screens, cell, margin);

  // At twice the friction rate the free glide keeps slowing down. Only a
  // snap should pull the robot faster. Limit its approach to avoid overshoot.
  const rate = to.x === projected.x && to.y === projected.y ? 2 * FRICTION : SNAP_RATE;
  const approach = (speed: number, distance: number) => {
    if (speed * distance <= 0) return 0;
    return Math.sign(speed) * Math.min(Math.abs(speed), rate * Math.abs(distance));
  };
  const entry = { x: approach(v.x, to.x - at.x), y: approach(v.y, to.y - at.y) };

  return { ...flight, v: entry, phase: "settling", to, rate };
}

/// Exact critically damped motion, carrying the glide's velocity into the spring.
function spring(flight: Flight & Landing, dt: number): Flight {
  const { at, v, to, rate } = flight;

  const decay = Math.exp(-rate * dt);
  const axis = (from: number, speed: number, target: number) => {
    const offset = from - target;
    const drift = (speed + rate * offset) * dt;
    return { at: target + (offset + drift) * decay, v: (speed - rate * drift) * decay };
  };
  const x = axis(at.x, v.x, to.x);
  const y = axis(at.y, v.y, to.y);

  if (Math.hypot(x.at - to.x, y.at - to.y) < 0.5 && Math.hypot(x.v, y.v) < 5) {
    return { ...flight, at: to, v: { x: 0, y: 0 }, phase: "done" };
  }

  return { ...flight, at: { x: x.at, y: y.at }, v: { x: x.v, y: y.v } };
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
