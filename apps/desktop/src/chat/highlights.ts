// Words the user marked in their chats: H, or the highlighter by a selection, marks the text
// selected in one turn, and the same key takes a mark off again. The server keeps them. They are
// painted over the text, as the find bar's matches are, so nothing is put into the chat's nodes.
import { createStore } from "zustand";
import { S } from "../bar/core.ts";
import type { ChatBody } from "../ui/turn.ts";
import { confirmSheet } from "../ui/menu.ts";
import { randomUuid } from "../ui/random-uuid.ts";
import { invoke } from "../ui/tauri.ts";
import { rangeMarkdown } from "./copy-markdown.ts";
import { jumpOnOpen, refreshSession } from "./history.ts";
import { findWords, type Span } from "./highlights-state.ts";
import { turnToPageOf } from "./reply-sections.tsx";
import { turnElement, turnsOf, viewOf, type Turn } from "./transcript.ts";
import { turnState } from "./turn-state.ts";

/// One mark, as the server keeps it (`Highlight`).
export interface ChatHighlight {
  id: string;
  session_id: string;
  /// Its chat's title.
  title: string;
  /// When a message of its turn was sent, in milliseconds.
  at: number;
  /// Where `text` starts in the words of the turn, about.
  start: number;
  text: string;
  markdown: string;
  created_at: number;
}

interface Highlights {
  /// Newest first; `null` until read, and for good from a server too old to have them.
  list: readonly ChatHighlight[] | null;
  /// The mark clicked in the chat, by id.
  picked: string | null;
}

export const highlights = createStore<Highlights>(() => ({ list: null, picked: null }));

const setList = (change: (list: readonly ChatHighlight[]) => readonly ChatHighlight[]) => highlights.setState(({ list }) => ({ list: change(list ?? []) }));
export const pickHighlight = (id: string | null) => { if (highlights.getState().picked !== id) highlights.setState({ picked: id }); };

/// Reads the marks again. What was read before stays when the server cannot be reached.
export async function loadHighlights(): Promise<void> {
  const list = await invoke<ChatHighlight[] | null>("list_highlights");
  highlights.setState({ list });
}

// ---------- Where the words are ----------

/// The words of a turn that can be marked: what the user said and what Thingy wrote.
const WORDS = ".dcoderen.user .said, .dcoderen.agent .dreplytext";
/// What is among them but not the turn's own words, such as copy buttons, drawings and the
/// address that stands beside a link.
const SKIPPED = 'button,script,style,svg,textarea,input,[aria-hidden="true"],.oui-block,.dlinkto';

/// The text nodes of a turn, and where each starts in `text`, all of them in a row.
interface Words { nodes: { node: Text; start: number }[]; text: string }

function wordsOf(turn: HTMLElement): Words {
  const nodes: Words["nodes"] = [];
  let text = "";

  for (const part of turn.querySelectorAll<HTMLElement>(WORDS)) {
    const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (!(node instanceof Text) || node.parentElement?.closest(SKIPPED)) continue;
      nodes.push({ node, start: text.length });
      text += node.data;
    }
  }

  return { nodes, text };
}

/// The part of `words` inside `range`, without the blanks at its ends; `null` without words.
function spanIn({ nodes, text }: Words, range: Range): Span | null {
  let start = Infinity, end = -1;

  for (const { node, start: at } of nodes) {
    if (!range.intersectsNode(node)) continue;
    const from = node === range.startContainer ? range.startOffset : 0;
    const to = node === range.endContainer ? range.endOffset : node.length;
    if (to <= from) continue;
    start = Math.min(start, at + from);
    end = at + to;
  }

  while (start < end && /\s/.test(text[start])) start++;
  while (end > start && /\s/.test(text[end - 1])) end--;
  return end > start ? { start, end } : null;
}

/// The ranges `span` covers, one for each text node with words in it.
function rangesOf({ nodes }: Words, span: Span): Range[] {
  return nodes.flatMap(({ node, start }) => {
    const from = Math.max(0, span.start - start), to = Math.min(node.length, span.end - start);
    if (to <= from || !node.data.slice(from, to).trim()) return [];
    const range = document.createRange();
    range.setStart(node, from);
    range.setEnd(node, to);
    return [range];
  });
}

/// The time that names `turn` to the server: its prompt's, or its reply's when the server started it.
const anchorOf = (turn: Turn) => turnState(turn).messageAt ?? viewOf(turn).actions?.at ?? null;

interface Mark { highlight: ChatHighlight; span: Span; ranges: Range[] }

/// The marks of `turn` that its words still have.
function marksOf(turn: Turn, words: Words): Mark[] {
  const at = turnState(turn).messageAt, replied = viewOf(turn).actions?.at ?? null;

  return (highlights.getState().list ?? []).flatMap(highlight => {
    if (highlight.session_id !== S.session || (highlight.at !== at && highlight.at !== replied)) return [];
    const span = findWords(words.text, highlight.text, highlight.start);
    return span ? [{ highlight, span, ranges: rangesOf(words, span) }] : [];
  });
}

/// Every mark on the page in `body`.
function shownMarks(body: ChatBody): Mark[] {
  if (!highlights.getState().list?.some(highlight => highlight.session_id === S.session)) return [];
  return turnsOf(body).flatMap(turn => {
    const element = turnElement(turn);
    return element ? marksOf(turn, wordsOf(element)) : [];
  });
}

// ---------- Painting ----------

/// The names `::highlight()` paints in style.css.
const MARKED = "chat-marked", LIT = "chat-marked-lit";
/// How long a mark opened from the list stays lit.
const LIT_MS = 2000;
let lit: string | null = null;
let litTimer = 0;

function paint(body: ChatBody) {
  if (!("highlights" in CSS)) return;
  const { picked } = highlights.getState();
  const plain = new Highlight(), bright = new Highlight();

  for (const { highlight, ranges } of shownMarks(body)) {
    const layer = highlight.id === lit || highlight.id === picked ? bright : plain;
    for (const range of ranges) layer.add(range);
  }

  // The find bar's matches show over the marks.
  plain.priority = bright.priority = -1;
  CSS.highlights.set(MARKED, plain);
  CSS.highlights.set(LIT, bright);
}

/// Keeps the marks of `body` painted while it is on screen, and picks the one clicked. Returns
/// what ends that.
export function watchHighlights(body: ChatBody): () => void {
  let frame = 0;
  const later = () => { frame ||= requestAnimationFrame(() => { frame = 0; paint(body); }); };
  const click = (event: MouseEvent) => {
    const { target } = event;
    if (!(target instanceof Element) || target.closest("a,button,summary,input,textarea") || !document.getSelection()?.isCollapsed) return pickHighlight(null);
    const hit = shownMarks(body).find(({ ranges }) => ranges.some(range => [...range.getClientRects()].some(rect =>
      event.clientX >= rect.left && event.clientX <= rect.right && event.clientY >= rect.top && event.clientY <= rect.bottom)));
    pickHighlight(hit?.highlight.id ?? null);
  };
  // The reply writer and React draw the words again as a chat goes on.
  const observer = new MutationObserver(later);
  observer.observe(body, { childList: true, subtree: true, characterData: true });
  body.addEventListener("click", click);
  const unsubscribe = highlights.subscribe(later);
  later();

  return () => {
    cancelAnimationFrame(frame);
    observer.disconnect();
    body.removeEventListener("click", click);
    unsubscribe();
    if ("highlights" in CSS) { CSS.highlights.delete(MARKED); CSS.highlights.delete(LIT); }
    pickHighlight(null);
  };
}

/// Where the picked mark is in `body`, as one range; `null` when none is.
export function pickedRange(body: ChatBody): Range | null {
  const { picked } = highlights.getState();
  const ranges = picked === null ? undefined : shownMarks(body).find(mark => mark.highlight.id === picked)?.ranges;
  const first = ranges?.[0], last = ranges?.at(-1);
  if (!first || !last) return null;
  const whole = first.cloneRange();
  whole.setEnd(last.endContainer, last.endOffset);
  return whole;
}

// ---------- Marking ----------

/// What H does to a selection: marks its words, or takes off the mark they are in.
export type HighlightAct = { kind: "add"; turn: Turn; words: Words; span: Span; range: Range } | { kind: "remove"; id: string };

/// What H does with `range`; `null` when it cannot be marked, such as across two turns or in a
/// reply still being written.
export function highlightAct(body: ChatBody, range: Range): HighlightAct | null {
  if (highlights.getState().list === null) return null;
  const turn = turnsOf(body).find(turn => turnElement(turn)?.contains(range.commonAncestorContainer));
  const element = turn ? turnElement(turn) : null;
  if (!turn || !element || !turnState(turn).done) return null;

  const words = wordsOf(element), span = spanIn(words, range);
  if (!span) return null;
  const inside = marksOf(turn, words).find(mark => mark.span.start <= span.start && mark.span.end >= span.end);
  return inside ? { kind: "remove", id: inside.highlight.id } : { kind: "add", turn, words, span, range };
}

/// The marked words as Markdown. Part of a code block, a table or inline code has none of the marks
/// that say what it is, so those are written here.
function markdownOf(range: Range, ranges: readonly Range[], text: string): string {
  const { commonAncestorContainer: inside } = range, element = inside instanceof Element ? inside : inside.parentElement;
  if (element?.closest("pre")) return `\`\`\`\`\n${text}\n\`\`\`\``;
  if (element?.closest("code")) return `\`${text}\``;
  if (!element?.closest("table")) return rangeMarkdown(range) || text;

  // A row to a line, with its cells apart.
  const rows = new Map<Element | null, Map<Element | null, string>>();
  for (const { startContainer, startOffset, endOffset } of ranges) {
    const parent = startContainer.parentElement, row = parent?.closest("tr") ?? null, cell = parent?.closest("td,th") ?? null;
    const cells = rows.get(row) ?? new Map<Element | null, string>();
    rows.set(row, cells);
    cells.set(cell, (cells.get(cell) ?? "") + (startContainer.textContent ?? "").slice(startOffset, endOffset));
  }
  return [...rows.values()].map(cells => [...cells.values()].map(cell => cell.trim().replace(/[\\`*_[\]<]/g, "\\$&")).join(" · ")).join("\n\n");
}

export async function runHighlight(act: HighlightAct): Promise<void> {
  if (act.kind === "remove") return removeHighlight(act.id);
  const session = S.session;
  if (!session) return;

  // Marks it runs over become one with it.
  const over = marksOf(act.turn, act.words).filter(mark => mark.span.start < act.span.end && mark.span.end > act.span.start);
  const start = Math.min(act.span.start, ...over.map(mark => mark.span.start)), end = Math.max(act.span.end, ...over.map(mark => mark.span.end));
  const ranges = rangesOf(act.words, { start, end }), whole = act.range.cloneRange(), last = ranges.at(-1);
  if (!last) return;
  whole.setStart(ranges[0].startContainer, ranges[0].startOffset);
  whole.setEnd(last.endContainer, last.endOffset);
  const text = act.words.text.slice(start, end), markdown = markdownOf(whole, ranges, text);

  try {
    // A turn that just ended has its time once the server's copy is read.
    if (anchorOf(act.turn) === null) await refreshSession(session);
    const at = anchorOf(act.turn);
    if (at === null) throw new Error("The chat is still being saved. Try again in a moment.");

    const id = randomUuid(), highlight = { id, session_id: session, at, start, text, markdown };
    setList(list => [{ ...highlight, title: "", created_at: Date.now() }, ...list]);

    try {
      const saved = await invoke<ChatHighlight>("add_highlight", { highlight });
      setList(list => list.map(other => other.id === id ? saved : other));
    } catch (error) {
      setList(list => list.filter(other => other.id !== id));
      throw error;
    }

    for (const { highlight } of over) await removeHighlight(highlight.id);
  } catch (error) {
    failed("Could not highlight the text", error);
  }
}

export async function removeHighlight(id: string): Promise<void> {
  const before = highlights.getState().list;
  pickHighlight(null);
  setList(list => list.filter(highlight => highlight.id !== id));

  try {
    await invoke("remove_highlight", { id });
  } catch (error) {
    const removed = before?.find(highlight => highlight.id === id);
    if (removed) setList(list => [removed, ...list].sort((a, b) => b.created_at - a.created_at));
    failed("Could not remove the highlight", error);
  }
}

function failed(title: string, error: unknown) {
  confirmSheet({ title, text: error instanceof Error ? error.message : String(error), action: "OK", run: async () => {} });
}

// ---------- Opening one from the list ----------

/// The next opening of the chat of `highlight` shows it in the middle, lit for a moment.
export function showOnOpen(highlight: ChatHighlight) {
  jumpOnOpen(highlight.session_id, highlight.at, turn => {
    const element = turnElement(turn);
    const range = element && marksOf(turn, wordsOf(element)).find(mark => mark.highlight.id === highlight.id)?.ranges[0];
    if (!range) return false;

    lit = highlight.id;
    clearTimeout(litTimer);
    litTimer = window.setTimeout(() => { lit = null; paint(turn.body); }, LIT_MS);
    paint(turn.body);
    turnToPageOf(range.startContainer);
    const { body } = turn, place = range.getBoundingClientRect(), area = body.getBoundingClientRect();
    body.scrollTop += place.top - area.top - body.clientHeight / 2 + place.height / 2;
    return true;
  });
}
