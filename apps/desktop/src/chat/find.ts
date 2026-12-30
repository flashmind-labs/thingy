import { createElement, createRef } from "react";
import { flushSync } from "react-dom";
import { createDocumentView } from "../ui/document-root.tsx";
import { FindView } from "./find-view.tsx";
import { showPlaceOf } from "./read-mode.ts";
import { nextMatch, searchPattern, textMatches } from "./find-state.ts";

export interface ChatSearch {
  body: HTMLElement & { stuck?: boolean };
  /// Draws the turns not in the page yet, so they are searched too.
  prepare: () => void;
}
/// The ranges one match covers, one for each text node it runs through.
type Match = Range[];

let active: { close: (focus?: boolean) => void; focus: () => void; move: (step: number) => void; shown: () => boolean } | null = null;

export function stepChatFind(step: number) {
  if (!active) return false;
  active.move(step);
  return true;
}

export function closeChatFind() {
  if (!active) return false;
  active.close();
  return true;
}

/// On a chat's body, shows all of it while it is searched.
const ALL_PAGES = "data-all-pages";

/// The names of the highlights that `::highlight()` paints in style.css.
const MATCH = "chat-match", CURRENT = "chat-match-current";

/** A find bar scoped to one conversation. */
export function openChatFind(chat: ChatSearch) {
  if (active?.shown()) { active.focus(); return; }
  active?.close(false);
  const { body } = chat;
  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  // The bar sits above the conversation it searches, in a host of its own.
  const layer = document.createElement("div");
  layer.className = "chat-find-layer";
  // The room the bar takes at the top of the chat does not move what the reader sees.
  const keepPlace = (change: () => void) => {
    const first = body.firstElementChild, top = first?.getBoundingClientRect().top ?? 0;
    change();
    if (first) body.scrollTop += first.getBoundingClientRect().top - top;
  };
  keepPlace(() => body.before(layer));
  const field = createRef<HTMLInputElement>();
  const root = createDocumentView(layer);
  let useRegex = false, statusText = "";
  const draw = () => flushSync(() => root.render(createElement(FindView, {
    field, error, status: statusText, regex: useRegex, disabled: !matches.length,
    input: () => { clearTimeout(timer); timer = window.setTimeout(() => { timer = 0; refresh(true); }, 100); },
    enter: reverse => move(reverse ? -1 : 1),
    toggleRegex: () => { useRegex = !useRegex; clearTimeout(timer); timer = 0; refresh(true); input.focus({ preventScroll: true }); },
    move, close: () => close(),
  })));
  let input: HTMLInputElement;
  let matches: Match[] = [], current = -1, timer = 0, updateTimer = 0, closed = false;
  let pattern: RegExp | null = null, error = "";
  let uncut: (() => void)[] = [];
  const changed = () => {
    updateTimer ||= window.setTimeout(() => { updateTimer = 0; refresh(false); }, 120);
  };
  const observer = new MutationObserver(changed);
  const navigation = new MutationObserver(() => { if (!layer.isConnected || !body.isConnected) close(false); });
  navigation.observe(document.body, { childList: true, subtree: true });

  /// Puts lines moved to show their match back to their start.
  function cutAgain() {
    for (const restore of uncut) restore();
    uncut = [];
  }
  /// Paints the matches over the text. React and the reply writer own the
  /// chat's nodes, so nothing is put in between them.
  function highlight() {
    if (!("highlights" in CSS)) return;
    const chosen = matches[current];
    const others = new Highlight(), one = new Highlight();

    // Added one by one: a letter in a long chat has more matches than a call takes arguments.
    for (const match of matches) for (const range of match) (match === chosen ? one : others).add(range);

    CSS.highlights.set(MATCH, others);
    CSS.highlights.set(CURRENT, one);
  }
  function count() {
    statusText = error ? "Invalid regex" : !input.value ? "" : matches.length ? `${current + 1} of ${matches.length}` : "No matches";
    draw();
  }
  function refresh(jump: boolean) {
    if (closed) return;
    const chosen = matches[current]?.[0];

    try {
      pattern = searchPattern(input.value, useRegex);
      error = "";
    } catch (e) {
      pattern = null;
      error = e instanceof Error ? e.message : String(e);
    }

    // What Read mode hides counts too.
    body.setAttribute(ALL_PAGES, "");
    matches = matchingRanges(body, pattern);
    body.removeAttribute(ALL_PAGES);
    // The same place in the text stays current when matches come or go before it.
    const kept = chosen ? matches.findIndex(([start]) => start.startContainer === chosen.startContainer && start.startOffset === chosen.startOffset) : -1;
    current = matches.length ? jump ? 0 : kept >= 0 ? kept : Math.min(Math.max(0, current), matches.length - 1) : -1;
    count();
    highlight();
    if (jump) show();
  }
  function show() {
    cutAgain();
    const selected = matches[current]?.[0];
    if (!selected) return;

    showPlaceOf(selected.startContainer);
    body.stuck = false;

    // Open command output and thoughts can scroll inside the conversation.
    for (let parent = selected.startContainer.parentElement; parent; parent = parent.parentElement) {
      const style = getComputedStyle(parent);
      if (parent !== body && style.overflowX === "hidden") uncover(parent, selected);

      const rect = selected.getBoundingClientRect(), area = parent.getBoundingClientRect();
      if (parent === body || /auto|scroll/.test(style.overflowY)) {
        parent.scrollTop += rect.top - area.top - parent.clientHeight / 2 + rect.height / 2;
      }

      if (/auto|scroll/.test(style.overflowX)) {
        if (rect.left < area.left) parent.scrollLeft += rect.left - area.left;
        else if (rect.right > area.right) parent.scrollLeft += rect.right - area.right;
      }

      if (parent === body) break;
    }
  }
  /// Moves text cut short, such as a step's long command, so that it shows the match.
  function uncover(box: HTMLElement, match: Range) {
    if (box.scrollWidth <= box.clientWidth && box.scrollHeight <= box.clientHeight) return;
    const { scrollLeft, scrollTop } = box, { textOverflow } = box.style;
    uncut.push(() => { box.style.textOverflow = textOverflow; box.scrollLeft = scrollLeft; box.scrollTop = scrollTop; });

    // The dots would stay, and hide the text scrolled in.
    box.style.textOverflow = "clip";
    const rect = match.getBoundingClientRect(), area = box.getBoundingClientRect();
    if (rect.left < area.left || rect.right > area.right) box.scrollLeft += rect.right - area.right;
    if (rect.top < area.top || rect.bottom > area.bottom) box.scrollTop += rect.bottom - area.bottom;
  }
  function move(step: number) {
    if (timer) { clearTimeout(timer); timer = 0; refresh(false); }
    current = nextMatch(current, matches.length, step);
    count(); highlight(); show();
  }
  function close(focus = true) {
    if (closed) return;
    closed = true;
    clearTimeout(timer); clearTimeout(updateTimer);
    observer.disconnect(); navigation.disconnect();
    cutAgain();
    if ("highlights" in CSS) { CSS.highlights.delete(MATCH); CSS.highlights.delete(CURRENT); }
    root.unmount(); keepPlace(() => layer.remove());
    if (active?.close === close) active = null;
    if (focus && previous?.isConnected) previous.focus({ preventScroll: true });
  }
  draw();
  if (!field.current) { root.unmount(); layer.remove(); return; }
  input = field.current;
  active = { close, move, shown: () => layer.isConnected, focus: () => { input.focus(); input.select(); } };
  active.focus();
  chat.prepare();
  observer.observe(body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["class", "open", "hidden"] });
  count();
}

const BLOCK = "p,pre,li,h1,h2,h3,h4,h5,h6,td,th,blockquote,summary,.dcoderen,.duser,.danswer,.dask,.dmsg,.dsrc,.dfile,.dachip";

/// Text that is not the chat's own words: buttons, except the sources and
/// files a reply names, a prompt's label for screen readers, and closed folds.
const SKIPPED = 'script,style,button:not(.dsrc,.dfile,.dachip),.dsrc i,textarea,.dcoderen.user > b,.dagent,[hidden],[aria-hidden="true"],.dthink:not(.open) .bd,.dtrun:not(.open) .bd,.ditems';

/** Match across inline markup, but never across separate messages or paragraphs. */
export function matchingRanges(root: HTMLElement, pattern: RegExp | null): Range[][] {
  if (!pattern) return [];
  const groups: { block: Element | null; nodes: Text[]; text: string }[] = [];
  const seen = new Map<HTMLElement, boolean>();
  const drawn = (element: HTMLElement) => {
    // Older web views have no such check, and count hidden text too.
    if (!seen.has(element)) seen.set(element, element.checkVisibility?.({ visibilityProperty: true }) ?? true);
    return seen.get(element);
  };
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);

  while (walker.nextNode()) {
    const node = walker.currentNode as Text, parent = node.parentElement;
    if (!node.data || !parent || parent.closest(SKIPPED) || !drawn(parent)) continue;
    const details = parent.closest("details:not([open])");
    if (details && !details.querySelector("summary")?.contains(node)) continue;
    const block = parent.closest(BLOCK) ?? parent.closest("div") ?? root;
    let group = groups.at(-1);
    if (!group || group.block !== block) { group = { block, nodes: [], text: "" }; groups.push(group); }
    group.nodes.push(node); group.text += node.data;
  }

  return groups.flatMap(group => {
    let first = 0, offset = 0;
    return textMatches(group.text, pattern).map(match => {
      while (first < group.nodes.length && offset + group.nodes[first].length <= match.start) offset += group.nodes[first++].length;
      const ranges: Range[] = [];
      let start = offset;

      for (let i = first; i < group.nodes.length && start < match.end; i++) {
        const node = group.nodes[i], range = document.createRange();
        range.setStart(node, Math.max(0, match.start - start));
        range.setEnd(node, Math.min(node.length, match.end - start));
        ranges.push(range);
        start += node.length;
      }

      return ranges;
    });
  });
}
