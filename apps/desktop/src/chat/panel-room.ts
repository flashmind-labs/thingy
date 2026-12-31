// Room for the side panel: the window grows to the right by the panel's width
// and uncovers it, and shrinks back over it. The chat keeps its place and size
// meanwhile, as `data-room` in `window.css` holds the columns still.
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { PANEL_MIN, panelWidth } from "./panel-state.ts";

/// The longest the window may take to reach its size before the columns are let go.
const ARRIVE_MS = 700;
/// Below this the panel covers the chat instead, as in `window.css`.
const BESIDE_MIN = 1041;

/// Whether the window was asked to grow, until it shrinks back.
let grown = false;
/// The width the window is on its way to.
let goal: number | null = null;
/// The columns as held now.
let held: { chat: number; panel: number } | null = null;
/// The latest move; an earlier one that ends does nothing.
let latest = 0;

const layout = () => document.querySelector<HTMLElement>(".cwin");
/// Where the width the user dragged the panel to is kept.
const PICKED = "thingy.panelWidth";

export function pickedWidth(): number | null {
  const width = Number(localStorage.getItem(PICKED) ?? NaN);
  return Number.isFinite(width) && width >= PANEL_MIN ? width : null;
}

export function pickWidth(width: number | null) {
  if (width === null) localStorage.removeItem(PICKED);
  else localStorage.setItem(PICKED, String(width));
}

/// The sidebar's column.
export function sideColumn(box: HTMLElement): number {
  return parseFloat(getComputedStyle(box).gridTemplateColumns) || 0;
}

/// The panel's width in a window `width` wide.
const panelIn = (box: HTMLElement, width: number) => panelWidth(width, sideColumn(box), pickedWidth());
/// The width that adds the panel to a window `width` wide.
const withPanel = (width: number) => Math.round(width + (pickedWidth() ?? Math.min(680, Math.max(380, width * .42 / .58))));
const animate = () => !matchMedia("(prefers-reduced-motion: reduce)").matches;

function hold(box: HTMLElement, chat: number, panel: number) {
  held = { chat, panel };
  box.style.setProperty("--chat-w", `${chat}px`);
  box.style.setProperty("--room-w", `${panel}px`);
  box.dataset.room = "";
}

function release(box: HTMLElement) {
  held = goal = null;
  delete box.dataset.room;
}

/// The width of the chat's column, and of the panel's when it is open.
function columns(box: HTMLElement): { chat: number; panel: number } {
  if (held) return held;
  const [, chat, panel = 0] = getComputedStyle(box).gridTemplateColumns.split(" ").map(parseFloat);
  if (panel > 0) return { chat, panel };
  // Full screen, the panel lies over the window and has no column.
  const full = document.querySelector(".cc-beside.full") ? panelIn(box, innerWidth) : 0;
  return { chat: chat - full, panel: full };
}

function arrived(width: number): Promise<void> {
  const there = () => Math.abs(innerWidth - width) < 2;
  if (there()) return Promise.resolve();

  return new Promise(resolve => {
    const end = () => { removeEventListener("resize", check); clearTimeout(late); resolve(); };
    const check = () => { if (there()) end(); };
    const late = setTimeout(end, ARRIVE_MS);
    addEventListener("resize", check);
  });
}

async function moveTo(command: "center_make_room" | "center_give_back_room", args: Record<string, unknown>): Promise<number | null> {
  try {
    const width = await invoke<unknown>(command, args);
    return typeof width === "number" ? width : null;
  } catch (e) {
    console.warn("sizing the window for the panel:", e);
    return null;
  }
}

/// Grows the window for a panel about to open. Where it cannot grow, the panel slides in over the chat's own room.
export async function makeRoom() {
  const box = layout();
  if (MOBILE || !box || grown) return;
  grown = true;
  const mine = ++latest, from = goal ?? innerWidth, { chat } = columns(box);
  hold(box, chat, withPanel(from) - from);

  const to = await moveTo("center_make_room", { width: withPanel(from), animate: animate() });
  if (to === null) grown = false;
  if (mine !== latest) return;
  if (to === null || to < BESIDE_MIN) { release(box); return; }

  goal = to;
  const panel = panelIn(box, to);
  hold(box, chat + to - from - panel, panel);
  // It is in place already, so letting go must not slide it in.
  box.dataset.uncovered = "";
  await arrived(to);
  if (mine === latest) release(box);
}

/// Shrinks the window over the closing panel. `slide` waits for a panel that
/// goes on its own first. False when the window stays as it is.
export async function giveRoomBack(slide: () => Promise<void>): Promise<boolean> {
  const box = layout();
  if (!box || !grown) return false;
  const mine = ++latest, from = goal ?? innerWidth, { chat, panel } = columns(box);
  if (innerWidth >= BESIDE_MIN) hold(box, chat, panel);
  if (document.querySelector(".cc-beside.full")) await slide();
  if (mine !== latest) return true;

  grown = false;
  const to = await moveTo("center_give_back_room", { animate: animate() });
  if (mine !== latest) return true;
  if (to === null) { release(box); return false; }

  goal = to;
  if (held) hold(box, chat + panel + to - from, panel);
  await arrived(to);
  return true;
}

/// Lets the columns go once the panel is gone.
export function roomDone() {
  const box = layout();
  if (!box) return;
  release(box);
  delete box.dataset.uncovered;
}
