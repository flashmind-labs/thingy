import { createStore } from "zustand";
import { releaseClick } from "../ui/followend.ts";
import type { ChatBody } from "../ui/turn.ts";
import { drawEarlier } from "./history.ts";
import { updateChatNavigation } from "./navigation-view.tsx";
import { bodyOf, headings, LEAD, revealItemOf, scrollToTop, sectionOf, showPage, titlesOf } from "./reply-dom.ts";
import { turnElement, turnsOf, viewOf, type Turn } from "./transcript.ts";
import { askText } from "./turns.ts";

// Read mode shows one long reply on its own, a section at a time. The reply
// stays the same elements in the chat's body; the rest of the chat is hidden.

/// How far past a page's end or start the reader scrolls to go to the next or
/// previous prompt, as a share of the chat's height.
const PAST = .5;
/// Wheel events further apart than this, in milliseconds, are two gestures.
const GESTURE_MS = 150;
/// How long after its last event, in milliseconds, a scroll past the page is given up.
const LET_GO_MS = 700;
/// The pixels of a line, for a wheel that counts in lines.
const LINE = 20;

/// The reply being read. `prompt` is what it answers, and `running` whether it is still written.
export interface OpenReply { body: ChatBody; text: HTMLElement; prompt: string; titles: readonly string[]; page: number; running: boolean }
/// 1 goes to the next prompt, -1 to the previous one.
type Way = 1 | -1;
/// A scroll past the page: what it goes to, and how much of the way it is, up to 1.
export interface Pull { way: Way; to: string; done: number }

export const readMode = createStore<{ open: OpenReply | null; pull: Pull | null }>(() => ({ open: null, pull: null }));

/// The page each reply was left on.
const leftOn = new WeakMap<HTMLElement, number>();

export const isReading = (body: ChatBody) => readMode.getState().open?.body === body;

/// The page of `text` that shows, null when Read mode does not show it.
export function pageOf(text: HTMLElement | null): number | null {
  const { open } = readMode.getState();
  return open && open.text === text ? open.page : null;
}

const nameOf = (turn: Turn) => askText(turn) || viewOf(turn).system || "The next reply";

/// The turns of `body` that are drawn.
const drawnTurns = (body: ChatBody) => turnsOf(body).flatMap(turn => { const element = turnElement(turn); return element ? [{ turn, element }] : []; });

/// Opens the long reply `text` at `page`, at the page's start or its end.
export function openReply(text: HTMLElement, page: number, from: "start" | "end" = "start") {
  const body = bodyOf(text), titles = titlesOf(text);
  if (!body || !titles.length) return;

  leaveReadMode();
  const turn = drawnTurns(body).find(({ element }) => element.contains(text))?.turn;
  const running = !!text.parentElement?.classList.contains("running");
  body.setAttribute("data-reading", "");
  text.parentElement?.setAttribute("data-open", "");
  readMode.setState({ open: { body, text, prompt: turn ? nameOf(turn) : "", titles, page, running } });
  turnPage(page, from);
}

/// Shows `page` of the reply being read.
export function turnPage(page: number, from: "start" | "end" = "start") {
  const { open } = readMode.getState();
  if (!open || page < 0 || page >= open.titles.length) return;

  const { body, text } = open;
  leftOn.set(text, page);
  readMode.setState({ open: { ...open, page }, pull: null });
  drawPage();

  releaseClick(body);
  body.stuck = false;
  body.scrollTop = from === "start" ? 0 : body.scrollHeight;
  updateChatNavigation(body);
}

/// Marks what the page shows. What the turn sent under the reply shows on its last page.
function drawPage() {
  const { open } = readMode.getState();
  if (!open) return;
  showPage(open.text, open.page);
  open.body.toggleAttribute("data-last-page", open.page === open.titles.length - 1);
}

/// Takes over what changed in the reply `text` as it is written.
export function replyChanged(text: HTMLElement, titles: readonly string[], running: boolean) {
  const { open } = readMode.getState();
  if (open?.text !== text) return;
  if (!titles.length) return leaveReadMode();
  readMode.setState({ open: { ...open, titles, running, page: Math.min(open.page, titles.length - 1) } });
  drawPage();
}

/// Shows the whole chat again, and leaves where it scrolls to the caller.
export function leaveReadMode() {
  const { open } = readMode.getState();
  if (!open) return;

  const { body, text } = open;
  readMode.setState({ open: null, pull: null });
  for (const mark of ["data-reading", "data-last-page", "data-pull"]) body.removeAttribute(mark);
  text.parentElement?.removeAttribute("data-open");
  showPage(text, null);
  updateChatNavigation(body);
}

/// Goes back to the chat, at the section that was being read.
export function closeReadMode() {
  const { open } = readMode.getState();
  if (!open) return;
  leaveReadMode();
  scrollToTop(open.page > 0 ? headings(open.text)[open.page] ?? open.text : open.text, false);
}

/// Makes the place of `node` in a chat show: its page in the reply being read, or the whole chat.
export function showPlaceOf(node: Node) {
  revealItemOf(node);
  const { open } = readMode.getState(), element = node.parentElement;
  if (!open || !element || !open.body.contains(node)) return;
  if (!open.text.contains(node)) return leaveReadMode();

  const block = [...open.text.children].find(child => child.contains(node));
  if (block) turnPage(sectionOf(open.text, block));
}

/// What comes after or before the reply being read: a long reply, or a turn without one.
interface Stop { name: string; element: HTMLElement; text: HTMLElement | null }

function stopFrom({ body, text }: OpenReply, way: Way): Stop | null {
  const longReplies = (element: HTMLElement) => [...element.querySelectorAll<HTMLElement>(".dreplytext")].filter(reply => headings(reply).length > 0);
  const turns = drawnTurns(body), at = turns.findIndex(({ element }) => element.contains(text));
  if (at < 0) return null;

  const { turn, element } = turns[at], own = longReplies(element), beside = own[own.indexOf(text) + way];
  if (beside) return { name: nameOf(turn), element, text: beside };

  const next = turns[at + way];
  if (next) return { name: nameOf(next.turn), element: next.element, text: longReplies(next.element).at(way > 0 ? 0 : -1) ?? null };
  return null;
}

/// Goes to `stop`: a long reply opens on the page it was left on, and a short one shows in the chat.
function goTo(stop: Stop, way: Way, body: ChatBody) {
  if (stop.text) return openReply(stop.text, Math.min(leftOn.get(stop.text) ?? 0, headings(stop.text).length - 1), way > 0 ? "start" : "end");

  leaveReadMode();
  releaseClick(body);
  body.stuck = false;
  const at = stop.element.getBoundingClientRect(), view = body.getBoundingClientRect();
  body.scrollTop += way > 0 ? at.top - view.top - LEAD : at.bottom - view.bottom + LEAD;
  updateChatNavigation(body);
}

/// Whether something between `target` and `body` still scrolls the way the wheel turns, as code or a map does.
function scrollsInside(target: EventTarget | null, body: ChatBody, way: Way) {
  for (let element = target instanceof Element ? target : null; element && element !== body; element = element.parentElement) {
    if (!/auto|scroll/.test(getComputedStyle(element).overflowY)) continue;
    if (way > 0 ? element.scrollHeight - element.clientHeight - element.scrollTop > 1 : element.scrollTop > 0) return true;
  }
  return false;
}

/// Takes the rest of the gesture that left a page, so its glide does not scroll what shows next.
function takeGlide(body: ChatBody) {
  const stop = () => body.removeEventListener("wheel", take, true);
  let timer = window.setTimeout(stop, GESTURE_MS);
  const take = (event: WheelEvent) => {
    event.preventDefault();
    event.stopImmediatePropagation();
    clearTimeout(timer);
    timer = window.setTimeout(stop, GESTURE_MS);
  };
  body.addEventListener("wheel", take, { capture: true, passive: false });
}

/// Goes to the next or previous prompt once the reader scrolls far enough past the page. The glide of a
/// scroll that began inside the page does not count, so nobody leaves a reply by accident.
export function watchPull(body: ChatBody): () => void {
  let last = -Infinity, counts = false, pulled = 0, letGo = 0;
  let stop: Stop | null = null;

  const show = (pull: Pull | null) => {
    readMode.setState({ pull });
    if (pull) body.setAttribute("data-pull", pull.way > 0 ? "next" : "previous");
    else body.removeAttribute("data-pull");
  };
  const giveUp = () => { clearTimeout(letGo); if (pulled) show(null); pulled = 0; };

  const wheel = (event: WheelEvent) => {
    const { open } = readMode.getState();
    if (open?.body !== body || event.defaultPrevented || event.ctrlKey || !event.deltaY || Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;

    const way = event.deltaY > 0 ? 1 : -1;
    const atEdge = (way > 0 ? body.scrollHeight - body.clientHeight - body.scrollTop <= 1 : body.scrollTop <= 0) && !scrollsInside(event.target, body, way);
    if (event.timeStamp - last > GESTURE_MS) counts = atEdge;
    last = event.timeStamp;
    if (!atEdge || Math.sign(pulled) === -way) giveUp();
    if (!atEdge || !counts) return;

    if (!pulled) {
      stop = stopFrom(open, way);
      if (!stop && way < 0 && drawEarlier(body)) stop = stopFrom(open, way);
    }
    if (!stop) return;

    event.preventDefault();
    pulled += event.deltaMode === WheelEvent.DOM_DELTA_LINE ? event.deltaY * LINE : event.deltaY;
    const done = Math.abs(pulled) / (body.clientHeight * PAST);
    clearTimeout(letGo);
    if (done < 1) {
      letGo = window.setTimeout(giveUp, LET_GO_MS);
      return show({ way, to: stop.name, done });
    }

    giveUp();
    takeGlide(body);
    goTo(stop, way, body);
  };
  body.addEventListener("wheel", wheel, { passive: false });
  return () => { body.removeEventListener("wheel", wheel); giveUp(); };
}
