// Text that just arrived in a reply fades in, colored by its age with the CSS
// Custom Highlight API, so the reply's own markup stays as it is.

/// How long, in milliseconds, new text takes to reach its full color.
const FADE_MS = 360;
/// The highlights text passes through, newest first, as `::highlight()` rules in `window.css`.
const STAGES = ["reply-new-1", "reply-new-2", "reply-new-3", "reply-new-4", "reply-new-5", "reply-new-6", "reply-new-7", "reply-new-8"] as const;
/// What shows whole or is drawn over, as `patchHtml` leaves it untyped.
const UNTYPED = "pre, svg, picture, video, audio, iframe, .oui-block, .ditems";

interface Mark { length: number; at: number }
interface Fade { marks: Mark[]; ranges: { stage: string; range: Range }[] }
const fades = new WeakMap<HTMLElement, Fade>();

/// Colors the newest text in `el` by its age at `now`. Gives whether some is still fading.
export function fadeNewText(el: HTMLElement, now: number): boolean {
  if (!("highlights" in CSS)) return false;

  const texts = typedTexts(el);
  const length = texts.reduce((sum, text) => sum + text.length, 0);
  const fade = fades.get(el) ?? { marks: [{ length: 0, at: -Infinity }], ranges: [] };
  fades.set(el, fade);
  dropRanges(fade);

  fade.marks.push({ length, at: now });
  // One mark older than the fade stays: the text before it has its full color.
  while (fade.marks.length > 1 && fade.marks[1]!.at <= now - FADE_MS) fade.marks.shift();

  let end = length;
  STAGES.forEach((stage, index) => {
    const oldest = now - FADE_MS * (index + 1) / STAGES.length;
    const start = Math.min(end, fade.marks.findLast(mark => mark.at <= oldest)?.length ?? 0);
    if (start < end) markText(fade, texts, stage, start, end);
    end = start;
  });

  return fade.ranges.length > 0;
}

/// Gives all text in `el` its full color at once.
export function endTextFade(el: HTMLElement) {
  const fade = fades.get(el);
  if (fade) dropRanges(fade);
  fades.delete(el);
}

function typedTexts(el: HTMLElement): Text[] {
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, node =>
    node instanceof Element ? node.matches(UNTYPED) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_SKIP : NodeFilter.FILTER_ACCEPT);
  const texts: Text[] = [];
  while (walker.nextNode()) if (walker.currentNode instanceof Text) texts.push(walker.currentNode);
  return texts;
}

/// Puts the characters from `start` to `end` of `texts` in the highlight `stage`.
function markText(fade: Fade, texts: readonly Text[], stage: string, start: number, end: number) {
  let highlight = CSS.highlights.get(stage);
  if (!highlight) CSS.highlights.set(stage, highlight = new Highlight());

  let before = 0;
  for (const text of texts) {
    const from = Math.max(start - before, 0), to = Math.min(end - before, text.length);
    before += text.length;

    if (from < to) {
      const range = document.createRange();
      range.setStart(text, from);
      range.setEnd(text, to);
      highlight.add(range);
      fade.ranges.push({ stage, range });
    }

    if (before >= end) return;
  }
}

function dropRanges(fade: Fade) {
  for (const { stage, range } of fade.ranges) CSS.highlights.get(stage)?.delete(range);
  fade.ranges = [];
}
