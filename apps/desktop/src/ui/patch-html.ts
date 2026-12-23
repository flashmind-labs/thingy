// A streaming reply is written again on each update. Blocks that did not change
// stay in the page, so what is drawn beside them does not load again.
interface Block { source: string; node: ChildNode }
const written = new WeakMap<HTMLElement, Block[]>();

export function patchHtml(el: HTMLElement, html: string) {
  const template = el.ownerDocument.createElement("template");
  template.innerHTML = html;
  const next = [...template.content.childNodes].map((node): Block => ({ source: "outerHTML" in node ? String(node.outerHTML) : node.textContent ?? "", node }));
  const last = written.get(el) ?? [];

  let kept = 0;
  while (kept < next.length && last[kept]?.source === next[kept]!.source && last[kept]!.node.parentNode === el) kept++;

  // What follows the last kept block goes, with anything drawn there.
  const end = kept ? last[kept - 1]!.node : null;
  while (el.lastChild && el.lastChild !== end) el.lastChild.remove();

  el.append(...next.slice(kept).map(block => block.node));
  written.set(el, [...last.slice(0, kept), ...next.slice(kept)]);
}
