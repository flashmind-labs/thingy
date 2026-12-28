import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { chatAsk } from "./chat-shell.tsx";
import { output, rangeMarkdown } from "./copy-markdown.ts";
import { insert } from "./compose.ts";
import { Icon } from "../ui/icons.tsx";
import type { ChatBody } from "../ui/turn.ts";
import { highlightAct, highlights, loadHighlights, pickedRange, pickHighlight, runHighlight, watchHighlights, type HighlightAct } from "./highlights.ts";
import { chipPlace, quoteBlock, withQuote, type Box } from "./quote-state.ts";

// Text selected in a chat's messages goes into the prompt as a quote on Q, and is marked on H
// (both in bar/keys.ts), or with the buttons shown by the selection.

/// What can be quoted from: the messages and the details of their steps.
const MESSAGE = ".dcoderen, .dstepd";

/// Puts the text selected in the chat's messages into the prompt as a quote,
/// focuses the prompt after it and clears the selection. False when nothing
/// quotable is selected.
export function quoteSelection(): boolean {
  const ask = chatAsk.current, selection = document.getSelection(), range = quotable(selection);
  const quote = range && quoteBlock(selectedText(range));
  if (!ask || !selection || !quote) return false;

  // Typed in after the draft, in place of its trailing blanks, so undo takes the quote back.
  const next = withQuote(ask.value, quote), from = ask.value.trimEnd().length;
  selection.removeAllRanges();
  ask.focus();
  ask.setSelectionRange(from, ask.value.length);
  insert(ask, next.value.slice(from));
  ask.setSelectionRange(next.caret, next.caret);
  ask.scrollTop = ask.scrollHeight;
  return true;
}

/// Marks the text selected in the chat's messages, or takes off the mark it is in or the one
/// clicked. False when there is nothing to mark.
export function highlightSelection(): boolean {
  const body = document.querySelector<ChatBody>("#body"), selection = document.getSelection(), range = quotable(selection);
  const { picked } = highlights.getState();
  const act: HighlightAct | null = range && body ? highlightAct(body, range) : picked !== null ? { kind: "remove", id: picked } : null;
  if (!act) return false;

  void runHighlight(act);
  selection?.removeAllRanges();
  return true;
}

/// Whether focus is where typing goes, so a Q there is a letter.
export function typingIn(el: Element): boolean {
  return el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || (el instanceof HTMLElement && el.isContentEditable);
}

/// The selection's range when both its ends are in the chat's messages.
function quotable(selection: Selection | null): Range | null {
  if (!selection || selection.isCollapsed || !selection.rangeCount || !selection.toString().trim()) return null;
  if (!inMessage(selection.anchorNode) || !inMessage(selection.focusNode)) return null;
  return selection.getRangeAt(0);
}

function inMessage(node: Node | null): boolean {
  const el = node instanceof Element ? node : node?.parentElement;
  const message = el?.closest(MESSAGE);
  return !!message && !!message.closest("#body");
}

/// A reply's markdown when the selection is inside one reply, as copying
/// gives, else the text as shown.
function selectedText(range: Range): string {
  const start = output(range.startContainer);
  if (start && start === output(range.endContainer)) return rangeMarkdown(range) || range.toString();
  return range.toString();
}

/// Where the selection ends on screen, in document order.
function endBox(range: Range): Box | null {
  const end = range.cloneRange();
  end.collapse(false);
  const rects = [...end.getClientRects(), ...[...range.getClientRects()].reverse()].filter(rect => rect.width || rect.height);
  return rects[0] ?? null;
}

/// The chat's messages on screen, inside the window.
function messageBounds(): Box | null {
  const body = document.querySelector("#body");
  if (!body) return null;
  const rect = body.getBoundingClientRect();
  return { left: Math.max(0, rect.left), top: Math.max(0, rect.top), right: Math.min(innerWidth, rect.right), bottom: Math.min(innerHeight, rect.bottom) };
}

/// `quote` for selected text, not for a mark clicked; `mark` is what H does there, if anything.
interface Anchor { end: Box; bounds: Box; quote: boolean; mark: HighlightAct["kind"] | null }

/// The buttons by the end of a quotable selection, or of a mark clicked: Quote and Highlight, or
/// Remove highlight. They go when the selection collapses or the chat scrolls.
export function SelectionActs({ body }: { body: ChatBody }) {
  const [anchor, setAnchor] = useState<Anchor | null>(null);
  const chip = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // The chat works without them, as with a server that cannot be reached.
    loadHighlights().catch(error => console.warn("loading highlights:", error));
    return watchHighlights(body);
  }, [body]);

  useEffect(() => {
    const update = () => {
      const selected = quotable(document.getSelection()), range = selected ?? pickedRange(body);
      const end = range && endBox(range), bounds = messageBounds();
      const mark = selected ? highlightAct(body, selected)?.kind ?? null : "remove";
      setAnchor(end && bounds ? { end, bounds, quote: !!selected, mark } : null);
    };
    const hide = (event: Event) => { if (event.target !== chip.current) { pickHighlight(null); setAnchor(null); } };
    document.addEventListener("selectionchange", update);
    document.addEventListener("scroll", hide, true);
    addEventListener("resize", update);
    const unsubscribe = highlights.subscribe(update);
    return () => {
      document.removeEventListener("selectionchange", update);
      document.removeEventListener("scroll", hide, true);
      removeEventListener("resize", update);
      unsubscribe();
    };
  }, [body]);

  useLayoutEffect(() => {
    const el = chip.current;
    if (!el || !anchor) return;
    const place = chipPlace(anchor.end, { width: el.offsetWidth, height: el.offsetHeight }, anchor.bounds);
    el.style.left = `${place.left}px`;
    el.style.top = `${place.top}px`;
    el.style.visibility = "visible";
  }, [anchor]);

  if (!anchor) return null;
  const mark = anchor.mark === "remove" ? "Remove highlight" : "Highlight";
  // Pressing a button keeps the selection it is about.
  return <div ref={chip} className="dselacts" id="quoteChip" role="toolbar" aria-label="Selected text" style={{ visibility: "hidden" }} onMouseDown={event => event.preventDefault()}>
    {anchor.quote && <button type="button" aria-label="Quote" title="Quote (Q)" onClick={() => { quoteSelection(); }}><Icon name="quote" /></button>}
    {anchor.mark && <button type="button" aria-label={mark} title={`${mark} (H)`} onClick={() => { highlightSelection(); }}><Icon name={anchor.mark === "remove" ? "unhighlight" : "highlight"} /></button>}
  </div>;
}
