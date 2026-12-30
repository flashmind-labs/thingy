// Sanitized Markdown rendering for browser mode (matching desktop's prompt_markup,
// document_html, and streamed assistant HTML segments).
import DOMPurify, { type UponSanitizeAttributeHook, type UponSanitizeElementHook } from "dompurify";
import { Marked } from "marked";

const marked = new Marked({
  gfm: true,
  breaks: true,
});

/// The elements a message may hold: those the desktop's cleaner allows by
/// default, without image maps, and the checkbox of a task list. The text of
/// any other element stays.
const TAGS = [
  "a", "abbr", "acronym", "article", "aside", "b", "bdi", "bdo", "blockquote", "br", "caption", "center", "cite", "code", "col", "colgroup",
  "data", "dd", "del", "details", "dfn", "div", "dl", "dt", "em", "figcaption", "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6",
  "header", "hgroup", "hr", "i", "img", "input", "ins", "kbd", "li", "mark", "nav", "ol", "p", "pre", "q", "rp", "rt", "rtc", "ruby", "s",
  "samp", "small", "span", "strike", "strong", "sub", "summary", "sup", "table", "tbody", "td", "th", "thead", "time", "tr", "tt", "u",
  "ul", "var", "wbr",
];
/// The attributes they may have. `type`, `checked` and `disabled` are the
/// checkbox's, and `class` stays only on a real fence.
const ATTRIBUTES = [
  "align", "alt", "checked", "cite", "class", "colspan", "datetime", "dir", "disabled", "height", "href", "hreflang", "lang", "rowspan",
  "scope", "span", "src", "start", "summary", "title", "type", "width",
];

/// The class names that tell how far a block the page draws is, such as
/// `openui-streaming`. Only the desktop's renderer writes them; as a fence's
/// word they are not a language.
const BLOCK_STATE = /^(openui|openui-lang|mermaid|svg|3d|scene3d)-(pending|streaming|source)$/i;

/// Removes every input but a task list's checkbox, which takes no click.
const checkboxOnly: UponSanitizeElementHook = node => {
  if (node instanceof HTMLInputElement && !(node.type === "checkbox" && node.disabled)) node.remove();
};

/// Keeps a class only on a real fence. The page draws cards and diagrams by
/// class, so the renderer writes `mark`, new for each render, at the start of
/// each fence's language, as `Mark` does in the desktop's `markdown.rs`. The
/// mark must open the value: quotes the message left open can put a real
/// fence's markup later in a value of its own.
function markedOnly(mark: string): UponSanitizeAttributeHook {
  const fence = `language-${mark}`;

  return (_element, attribute) => {
    const { attrName, attrValue } = attribute;

    if (attrName !== "class") {
      // DOMPurify lets a picture be a `data:` address; the desktop does not.
      if (attrValue.includes(mark) || (attrName === "src" && attrValue.startsWith("data:"))) attribute.keepAttr = false;
      return;
    }

    // The info string's entities are decoded by now, so its first word is the language.
    const word = attrValue.startsWith(fence) ? attrValue.slice(fence.length).trim().split(/\s/)[0] ?? "" : "";
    if (word && !BLOCK_STATE.test(word)) attribute.attrValue = `language-${word}`;
    else attribute.keepAttr = false;
  };
}

export type MarkdownAuthor = "thingy" | "other";

type PendingLink = { kind: "link"; destOpen: number } | { kind: "image"; start: number };
type LinkDest = { kind: "closed"; end: number } | { kind: "pending" } | { kind: "invalid" };

const ASCII_PUNCT = /^[!"#$%&'()*+,\-./:;<=>?@[\\\]^_`{|}~]$/;

/// Opens a fenced code block line, past leading spaces, tabs, or blockquote `>` markers.
function openFence(line: string): { mark: string; len: number } | null {
  const trimmed = line.replace(/^[ \t>]+/, "");
  const mark = trimmed[0];
  if (mark !== "`" && mark !== "~") return null;

  let len = 0;
  while (trimmed[len] === mark) len++;
  const info = trimmed.slice(len);
  if (len < 3 || (mark === "`" && info.includes("`"))) return null;
  return { mark, len };
}

function closesFence(open: { mark: string; len: number }, line: string): boolean {
  const close = openFence(line);
  if (!close || close.mark !== open.mark || close.len < open.len) return false;
  return line.replace(/^[ \t>]+/, "").slice(close.len).trim() === "";
}

/// The last non-blank block of `markdown` when not inside an open fenced code block.
function tailOutsideFences(markdown: string): { blockStart: number; tail: string } | null {
  let fenced: { mark: string; len: number } | null = null;
  let blockStart = 0;
  let offset = 0;

  for (const line of markdown.match(/[^\n]*\n|[^\n]+/g) ?? []) {
    const next = offset + line.length;

    if (fenced) {
      if (closesFence(fenced, line)) {
        fenced = null;
        blockStart = next;
      }
      offset = next;
      continue;
    }

    const opened = openFence(line);
    if (opened) {
      fenced = opened;
      offset = next;
      continue;
    }

    if (line.replace(/^[ \t>]+/, "").trim() === "") blockStart = next;
    offset = next;
  }

  return fenced ? null : { blockStart, tail: markdown.slice(blockStart) };
}

function hasTableDelimiter(block: string): boolean {
  return block.split("\n").slice(1).some(line => {
    const trimmed = line.replace(/^[ \t>]+/, "").trim();
    return trimmed.includes("|") && trimmed.includes("-") && /^[|\-: \t]+$/.test(trimmed);
  });
}

function findClosingTicks(text: string, from: number, ticks: number): number | null {
  let i = from;
  while (i < text.length) {
    if (text[i] !== "`") { i++; continue; }
    let run = 0;
    while (text[i + run] === "`") run++;
    if (run === ticks) return i + run;
    i += run;
  }
  return null;
}

function skipOneNewline(text: string, i: number): number | null {
  if (text[i] === "\r") i++;
  if (text[i] === "\n") i++;
  while (text[i] === " " || text[i] === "\t" || text[i] === ">") i++;
  return text[i] === "\n" || text[i] === "\r" ? null : i;
}

function skipSpnl(text: string, i: number): number | null {
  while (text[i] === " " || text[i] === "\t") i++;
  if (text[i] === "\n" || text[i] === "\r") return skipOneNewline(text, i);
  return i;
}

function parseAfterDest(text: string, start: number): LinkDest {
  if (start === text.length) return { kind: "pending" };
  if (text[start] === ")") return { kind: "closed", end: start + 1 };
  const first = text[start];
  if (first !== " " && first !== "\t" && first !== "\n" && first !== "\r") return { kind: "invalid" };

  const spaced = skipSpnl(text, start);
  if (spaced === null) return { kind: "invalid" };
  if (spaced === text.length) return { kind: "pending" };
  if (text[spaced] === ")") return { kind: "closed", end: spaced + 1 };

  const open = text[spaced];
  const close = open === "\"" ? "\"" : open === "'" ? "'" : open === "(" ? ")" : null;
  if (!close) return { kind: "invalid" };

  let i = spaced + 1;
  while (i < text.length) {
    const ch = text[i]!;
    if (ch === "\\") {
      if (i + 1 === text.length) return { kind: "pending" };
      i += ASCII_PUNCT.test(text[i + 1]!) ? 2 : 1;
      continue;
    }
    if (ch === "(" && close === ")") return { kind: "invalid" };
    if (ch === close) {
      const after = skipSpnl(text, i + 1);
      if (after === null) return { kind: "invalid" };
      if (after === text.length) return { kind: "pending" };
      return text[after] === ")" ? { kind: "closed", end: after + 1 } : { kind: "invalid" };
    }
    if (ch === "\n" || ch === "\r") {
      const next = skipOneNewline(text, i);
      if (next === null) return { kind: "invalid" };
      i = next;
      continue;
    }
    i++;
  }

  return { kind: "pending" };
}

function parseInlineDest(text: string, offset: number, state: { bareInvalidBefore: number }): LinkDest {
  const start = skipSpnl(text, 0);
  if (start === null) return { kind: "invalid" };
  if (start === text.length) return { kind: "pending" };
  if (text[start] === ")") return { kind: "closed", end: start + 1 };

  if (text[start] === "<") {
    let i = start + 1;
    while (i < text.length) {
      const ch = text[i]!;
      if (ch === "\\") {
        if (i + 1 === text.length) return { kind: "pending" };
        i += ASCII_PUNCT.test(text[i + 1]!) ? 2 : 1;
        continue;
      }
      if (ch === ">") return parseAfterDest(text, i + 1);
      if (ch === "<" || ch === "\n" || ch === "\r") return { kind: "invalid" };
      i++;
    }
    return { kind: "pending" };
  }

  if (offset + start < state.bareInvalidBefore) return { kind: "invalid" };

  let depth = 0;
  let i = start;
  while (i < text.length) {
    const ch = text[i]!;
    const code = ch.charCodeAt(0);
    if (ch === "\\") {
      if (i + 1 === text.length) return { kind: "pending" };
      if (ASCII_PUNCT.test(text[i + 1]!)) { i += 2; continue; }
    }
    if (ch === "(") {
      if (depth >= 32) return { kind: "invalid" };
      depth++;
      i++;
    } else if (ch === ")") {
      if (depth === 0) return { kind: "closed", end: i + 1 };
      depth--;
      i++;
    } else if (ch === " " || ch === "\t" || ch === "\n" || ch === "\r") {
      if (depth > 0) return { kind: "invalid" };
      const result = parseAfterDest(text, i);
      if (result.kind === "invalid") state.bareInvalidBefore = Math.max(state.bareInvalidBefore, offset + i);
      return result;
    } else if (code < 0x20 || code === 0x7f) {
      return { kind: "invalid" };
    } else {
      i++;
    }
  }

  return { kind: "pending" };
}

function findPendingLink(tail: string): PendingLink | null {
  const table = hasTableDelimiter(tail);
  const openers: { start: number; isImage: boolean; active: boolean }[] = [];
  const state = { bareInvalidBefore: 0 };
  let i = 0;

  while (i < tail.length) {
    const ch = tail[i]!;
    if (ch === "\\") {
      i += i + 1 < tail.length && ASCII_PUNCT.test(tail[i + 1]!) ? 2 : 1;
      continue;
    }
    if (ch === "`") {
      let ticks = 0;
      while (tail[i + ticks] === "`") ticks++;
      const end = findClosingTicks(tail, i + ticks, ticks);
      if (end === null) return null;
      i = end;
      continue;
    }
    if (ch === "<" && tail.startsWith("<!--", i)) {
      const end = tail.indexOf("-->", i + 4);
      if (end < 0) return null;
      i = end + 3;
      continue;
    }
    if (ch === "$" && tail[i + 1] === "$") {
      const end = tail.indexOf("$$", i + 2);
      if (end < 0) return null;
      i = end + 2;
      continue;
    }
    if (ch === "|" && table) {
      openers.length = 0;
      i++;
      continue;
    }
    if (ch === "!" && tail[i + 1] === "[") {
      openers.push({ start: i, isImage: true, active: true });
      i += 2;
      continue;
    }
    if (ch === "[") {
      openers.push({ start: i, isImage: false, active: true });
      i++;
      continue;
    }
    if (ch === "]") {
      const opener = openers.pop();
      if (!opener || tail[i + 1] !== "(") { i++; continue; }

      const destStart = i + 2;
      const parsed = parseInlineDest(tail.slice(destStart), destStart, state);
      if (parsed.kind === "closed" && opener.active) {
        if (!opener.isImage) {
          for (const earlier of openers) if (!earlier.isImage) earlier.active = false;
        }
        i = destStart + parsed.end;
        continue;
      }
      if (parsed.kind === "pending") {
        if (!opener.active) return null;
        return opener.isImage ? { kind: "image", start: opener.start } : { kind: "link", destOpen: i + 1 };
      }
    }
    i++;
  }

  return null;
}

/// Hides the target of a trailing unclosed inline link or image while a reply
/// streams: a link shows its label without an `href` until `)` arrives, and an
/// incomplete image waits until its target closes.
function closePendingLink(markdown: string, mark: string): string {
  if (!markdown.includes("](")) return markdown;
  const outside = tailOutsideFences(markdown);
  if (!outside || !outside.tail.includes("](")) return markdown;

  const found = findPendingLink(outside.tail);
  if (!found) return markdown;
  if (found.kind === "image") return markdown.slice(0, outside.blockStart + found.start);
  return `${markdown.slice(0, outside.blockStart + found.destOpen)}(https://${mark}.invalid)`;
}

export function renderMarkdownHtml(text: string, author: MarkdownAuthor = "thingy"): string {
  if (!text) return "";

  // `randomUUID` is missing on a page served over plain HTTP.
  const mark = crypto.getRandomValues(new Uint32Array(4)).join("-");
  const source = author === "thingy" ? closePendingLink(text, mark) : text;
  const rendered = marked.parse(source, {
    async: false,
    walkTokens: token => { if (token.type === "code" && token.lang) token.lang = mark + token.lang; },
  });
  const hook = markedOnly(mark);
  DOMPurify.addHook("uponSanitizeElement", checkboxOnly);
  DOMPurify.addHook("uponSanitizeAttribute", hook);

  try {
    const clean = DOMPurify.sanitize(rendered, {
      ALLOWED_TAGS: TAGS,
      ALLOWED_ATTR: ATTRIBUTES,
      ALLOW_DATA_ATTR: false,
      ALLOW_ARIA_ATTR: false,
    });

    // Markup a message left open can turn a fence's markup into text.
    return clean.replaceAll(mark, "");
  } finally {
    DOMPurify.removeHook("uponSanitizeElement", checkboxOnly);
    DOMPurify.removeHook("uponSanitizeAttribute", hook);
  }
}
