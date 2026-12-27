import { drawLatest } from "../chat/chat.ts";
import { heightBelowPill } from "../chat/model-state.ts";
import { $, bar, PANE } from "./core.ts";
import { invoke } from "../ui/tauri.ts";
import { ZOOMED } from "../ui/zoom-state.ts";

// ---------- Size ----------

/// Floating over the bar, so they take no height of their own.
export const FLOATING = new Set(["latest", "map", "keys", "viewer", "saved", "switcher", "quoteChip", "ddrop"]);
/// How tall the bar gets while a picture or reader is open, within the screen.
export const VIEWER_HEIGHT = 560;
export const scrolls = (el: Element) => el.classList.contains("dbody") || el.classList.contains("dlist") || el.classList.contains("dkeys");
const parsePx = (value: string) => parseFloat(value) || 0;

function isFloating(el: HTMLElement): boolean {
  if (FLOATING.has(el.id)) return true;

  const { position } = window.getComputedStyle(el);
  return position === "absolute" || position === "fixed";
}

/// How tall a scrollable or flex-growing box needs to be for its content,
/// independent of any extra height it stretched to inside the `100vh` bar.
function contentHeight(el: HTMLElement): number {
  const style = window.getComputedStyle(el);
  if (style.display === "none") return 0;

  const padTop = parsePx(style.paddingTop);
  const padBottom = parsePx(style.paddingBottom);
  const borderTop = parsePx(style.borderTopWidth);
  const borderBottom = parsePx(style.borderBottomWidth);
  const top = el.getBoundingClientRect().top;
  let bottom = 0;
  let hasChild = false;

  for (const child of boxes(el)) {
    if (isFloating(child)) continue;

    const childStyle = window.getComputedStyle(child);
    if (childStyle.display === "none") continue;

    hasChild = true;
    const edge = child.getBoundingClientRect().bottom - top + el.scrollTop + parsePx(childStyle.marginBottom);
    if (edge > bottom) bottom = edge;
  }

  if (!hasChild) {
    return el.textContent?.trim() ? el.scrollHeight : padTop + padBottom + borderTop + borderBottom;
  }

  return Math.max(padTop + borderTop, bottom) + padBottom + borderBottom;
}

/// How tall `el` is with all of its content, scrolled or not.
const tall = (el: HTMLElement) => {
  const style = window.getComputedStyle(el);
  if (style.display === "none") return 0;

  return scrolls(el) || parsePx(style.flexGrow) > 0
    ? contentHeight(el)
    : el.getBoundingClientRect().height;
};

export const natural = (el: Element) => boxes(el).reduce((n, c) => isFloating(c) ? n : n + tall(c), 0);
let fitFrame = 0, barHeight = 0, windowHeight = 0;
/// Display-contents wrappers have no box; their children contribute instead.
/// `wrappers` collects the wrappers passed through.
function boxes(parent: Element, wrappers: Set<Node> | null = null): HTMLElement[] {
  return [...parent.children].flatMap(child => {
    if (!(child instanceof HTMLElement)) return [];
    if (window.getComputedStyle(child).display !== "contents") return [child];

    wrappers?.add(child);
    return boxes(child, wrappers);
  });
}
/// Makes the next fit resize the bar even to the height it had.
export function forgetHeight() { barHeight = 0; }
/// Sizes the bar to its content once per frame, so a streaming reply does
/// not resize the window on every token. In a window's pane the bar does
/// not size its window, so nothing is measured.
export function fit() {
  fitFrame ||= requestAnimationFrame(() => {
    fitFrame = 0;
    if (!PANE) resize();
    drawLatest();
  });
}

function resize() {
  let height = 2;
  for (const el of boxes(bar)) if (!isFloating(el)) height += tall(el);
  if ($("#viewer") || $(".dreader")) height = Math.max(height, VIEWER_HEIGHT);
  for (const sheet of bar.querySelectorAll<HTMLElement>("#keys, .lsheet")) {
    height = Math.max(height, natural(sheet) + 2);
  }
  height = Math.ceil(height - 0.01);

  // The model picker floats over the bar and past its bottom edge: the bar keeps the size it had,
  // and only its window, clear around them, makes room.
  const pill = $("#modelAsk[aria-expanded=true]");
  let room = height;

  if (pill) {
    if (!bar.style.height) bar.style.height = `${window.innerHeight}px`;
    height = parsePx(bar.style.height);
    room = Math.max(height, Math.ceil(heightBelowPill(pill.getBoundingClientRect().bottom)));
  }

  if (height === barHeight && room === windowHeight) return;
  barHeight = height;
  windowHeight = room;
  invoke("resize_bar", { height, room }).catch(() => {});
}

/// The window took its size with the picker over the bar, or without it again. The bar fills its
/// window again once that shrank back, so it never shows stretched, and the window's shadow
/// follows what is drawn by then.
function settle() {
  if (!bar.style.height) return;
  if (!$("#modelAsk[aria-expanded=true]") && window.innerHeight <= barHeight + 1) bar.style.height = "";
  requestAnimationFrame(() => requestAnimationFrame(() => { invoke("redraw_bar_shadow").catch(() => {}); }));
}
if (!PANE) window.addEventListener("resize", settle);

const sizer = new ResizeObserver(fit);
/// The elements whose children are the boxes `sizer` watches.
let parents = new Set<Node>();
function observeBoxes() {
  sizer.disconnect();
  const bodies: Element[] = [bar, ...bar.querySelectorAll(".dbody")];
  parents = new Set(bodies);
  for (const parent of bodies) for (const el of boxes(parent, parents)) sizer.observe(el);
}
/// By node type, so the bar also runs in a test DOM without its globals.
const isElement = (node: Node): node is Element => node.nodeType === 1;
const holdsBody = (node: Node) => isElement(node) && (node.matches(".dbody") || node.querySelector(".dbody") !== null);

// The window's height is the page's zoomed, so a new zoom resizes it at the same page height.
window.addEventListener(ZOOMED, () => { forgetHeight(); fit(); });
// Text and rows inside a box only fit; the boxes change only with their parents' children.
new MutationObserver(records => {
  const moved = records.some(r => r.type === "childList" && (parents.has(r.target) || [...r.addedNodes, ...r.removedNodes].some(holdsBody)));
  if (moved) observeBoxes();

  fit();
}).observe(bar, { childList: true, subtree: true, characterData: true });

