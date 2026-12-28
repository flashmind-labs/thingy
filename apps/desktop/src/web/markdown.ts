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

export function renderMarkdownHtml(text: string): string {
  if (!text) return "";

  // `randomUUID` is missing on a page served over plain HTTP.
  const mark = crypto.getRandomValues(new Uint32Array(4)).join("-");
  const rendered = marked.parse(text, {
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
