import { invoke } from "../ui/tauri.ts";
import { advance, launch, readThrown, screenFor, type Flight } from "./throw-state.ts";

export interface ThrowAnimation {
  cancel(): void;
  catch(): void;
}

export function animateThrow(payload: unknown, robot: HTMLElement, ended: () => void): ThrowAnimation | null {
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const thrown = readThrown(payload);
  const start = thrown && launch(thrown);

  if (!start || motion.matches) return null;

  let current: Flight = start;
  let sent = start.at;
  let busy = false;
  let stopped = false;
  let squash: Animation | null = null;
  let time = performance.now();
  let frame = requestAnimationFrame(tick);
  motion.addEventListener("change", catchThrow);

  function cancel() {
    stopped = true;
    cancelAnimationFrame(frame);
    squash?.cancel();
    motion.removeEventListener("change", catchThrow);
    ended();
  }

  function catchThrow() {
    cancel();
    void invoke("throw_avatar", { ...sent, last: true }).catch(() => {});
  }

  function tick(now: number) {
    const previous = current;
    current = advance(previous, (now - time) / 1000);
    time = now;

    if (previous.phase === "flying") {
      const impact = compress(robot, previous, current);
      if (impact) {
        squash?.cancel();
        squash = impact;
      }
    }

    if (current.phase !== "done") frame = requestAnimationFrame(tick);
    if (!busy) send();
  }

  // The clock keeps running during IPC. A slow reply only owes the latest
  // position, including the final move that saves the spot.
  function send() {
    const last = current.phase === "done";
    const { x, y } = current.at;

    if (!last && Math.round(x) === Math.round(sent.x) && Math.round(y) === Math.round(sent.y)) return;

    busy = true;
    sent = current.at;
    void invoke<boolean>("throw_avatar", { x, y, last }).catch(() => false).then(going => {
      busy = false;
      if (stopped) return;
      if (!going || last) cancel();
      else if (current.at !== sent) send();
    });
  }

  return { cancel, catch: catchThrow };
}

// A short squeeze normal to the wall. The cell's layout and native hit area stay fixed.
function compress(robot: HTMLElement, before: Flight, after: Flight): Animation | null {
  const scale = screenFor(before.at, before.screens).scale;
  const amount = (v: number, next: number) => v * next < 0 ? Math.min(0.09, Math.abs(v) / scale / 24000) : 0;
  const x = amount(before.v.x, after.v.x);
  const y = amount(before.v.y, after.v.y);

  if (Math.max(x, y) < 0.01) return null;

  return robot.animate([
    { transform: `scale(${1 - x + y / 2}, ${1 - y + x / 2})` },
    { transform: "scale(1)" },
  ], { duration: 150, easing: "ease-out" });
}
