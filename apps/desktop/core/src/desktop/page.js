// Runs in a Chrome page through AppleScript's `execute javascript`, which
// gives back the value of the last expression. `chrome.rs` appends the
// request as a JSON argument, so this file is one function expression that
// answers with a JSON string. Usable elements get a `data-thingy-ref`
// number, which they keep on later reads while the page keeps them.
(function (request) {
  "use strict";

  const REF = "data-thingy-ref";
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "CANVAS", "IFRAME", "HEAD", "META", "LINK"]);
  const BLOCK = new Set([
    "ADDRESS", "ARTICLE", "ASIDE", "BLOCKQUOTE", "BR", "DD", "DETAILS", "DIALOG", "DIV", "DL", "DT", "FIELDSET",
    "FIGCAPTION", "FIGURE", "FOOTER", "FORM", "H1", "H2", "H3", "H4", "H5", "H6", "HEADER", "HR", "LI", "MAIN",
    "NAV", "OL", "P", "PRE", "SECTION", "SUMMARY", "TABLE", "TD", "TH", "TR", "UL",
  ]);
  const ROLES = new Set([
    "button", "link", "checkbox", "radio", "tab", "menuitem", "menuitemcheckbox", "menuitemradio", "switch",
    "option", "combobox", "textbox", "searchbox", "slider", "spinbutton", "treeitem",
  ]);
  const TEXT_INPUTS = new Set(["", "text", "search", "email", "url", "tel", "number", "password", "date", "time", "datetime-local", "month", "week"]);
  const NAME_CHARS = 80;
  const VALUE_CHARS = 80;
  const FOUND_CHARS = 200;

  function answer(result) {
    return JSON.stringify(Object.assign({ title: document.title, url: location.href }, result));
  }

  // ---------- Reading ----------

  function read(maxChars) {
    const out = new Writer(maxChars, nextRef());
    walk(document.body || document.documentElement, out);
    return { text: out.finish(), truncated: out.full };
  }

  function find(selector, max) {
    const found = Array.from(document.querySelectorAll(selector));
    const next = nextRef();
    const lines = found.slice(0, max).map(el => {
      const line = describe(el, next);
      const text = squeeze(el.innerText || el.textContent || "");
      const name = name_of(el);
      return text && text !== name ? line + ": " + cut(text, FOUND_CHARS) : line;
    });
    const text = lines.length ? lines.join("\n") : "Nothing on the page matches " + selector + ".";
    return { text, truncated: found.length > max };
  }

  /// Writes the page one block a line, with elements in place, up to a budget.
  function Writer(maxChars, next) {
    this.lines = [];
    this.line = "";
    this.size = 0;
    this.full = false;
    this.max = maxChars;
    this.next = next;
  }
  Writer.prototype.text = function (text) {
    if (this.full || !text) return;
    if (this.line && !this.line.endsWith(" ")) this.line += " ";
    this.line += text;
    this.size += text.length + 1;
    if (this.size > this.max) this.full = true;
  };
  Writer.prototype.block = function () {
    const line = this.line.trim();
    if (line) this.lines.push(line);
    this.line = "";
  };
  Writer.prototype.finish = function () {
    this.block();
    let text = this.lines.join("\n");
    if (text.length > this.max) text = text.slice(0, this.max);
    return text;
  };

  function walk(node, out) {
    if (out.full) return;
    if (node.nodeType === Node.TEXT_NODE) {
      out.text(squeeze(node.data));
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const el = node;
    if (SKIP.has(el.tagName.toUpperCase()) || !shown(el)) return;
    const block = BLOCK.has(el.tagName);

    if (block) out.block();

    if (usable(el)) {
      out.text(describe(el, out.next));
    } else {
      if (/^H[1-6]$/.test(el.tagName)) out.text("#".repeat(Number(el.tagName[1])));
      const img = el.tagName === "IMG" ? el.getAttribute("alt") : null;
      if (img) out.text("image \"" + cut(squeeze(img), NAME_CHARS) + "\"");
      if (el.shadowRoot) for (const child of el.shadowRoot.childNodes) walk(child, out);
      for (const child of el.childNodes) walk(child, out);
    }

    if (block) out.block();
  }

  function shown(el) {
    if (el.hidden || el.getAttribute("aria-hidden") === "true") return false;
    if (typeof el.checkVisibility === "function") return el.checkVisibility({ visibilityProperty: true });
    const style = getComputedStyle(el);
    return style.display !== "none" && style.visibility !== "hidden";
  }

  function usable(el) {
    const tag = el.tagName;
    if (tag === "A") return el.hasAttribute("href");
    if (tag === "INPUT") return el.type !== "hidden";
    if (tag === "BUTTON" || tag === "SELECT" || tag === "TEXTAREA" || tag === "SUMMARY") return true;
    if (el.isContentEditable && !(el.parentElement && el.parentElement.isContentEditable)) return true;
    return ROLES.has((el.getAttribute("role") || "").toLowerCase());
  }

  /// `[12] button "Save"`, numbering `el` if it has no number yet.
  function describe(el, next) {
    let ref = el.getAttribute(REF);
    if (!ref) {
      ref = String(next.value++);
      el.setAttribute(REF, ref);
    }
    let line = "[" + ref + "] " + role_of(el);
    const name = name_of(el);
    if (name) line += " \"" + name + "\"";
    const value = value_of(el);
    if (value) line += " value=\"" + value + "\"";
    if (el.disabled || el.getAttribute("aria-disabled") === "true") line += " disabled";
    if (el.checked || el.getAttribute("aria-checked") === "true") line += " checked";
    if (el.getAttribute("aria-expanded") === "true") line += " expanded";
    if (el.getAttribute("aria-selected") === "true" || el.getAttribute("aria-current")) line += " current";
    if (el.tagName === "A") {
      const href = short_href(el);
      if (href) line += " " + href;
    }
    return line;
  }

  /// The number after the highest one on the page: numbers already given stay.
  function nextRef() {
    let max = 0;
    for (const el of document.querySelectorAll("[" + REF + "]")) {
      const ref = Number(el.getAttribute(REF));
      if (ref > max) max = ref;
    }
    return { value: max + 1 };
  }

  function role_of(el) {
    const role = (el.getAttribute("role") || "").toLowerCase();
    if (role) return role;
    switch (el.tagName) {
      case "A": return "link";
      case "BUTTON": case "SUMMARY": return "button";
      case "SELECT": return "select";
      case "TEXTAREA": return "textbox";
      case "INPUT":
        if (el.type === "checkbox" || el.type === "radio") return el.type;
        if (["submit", "button", "reset", "image"].includes(el.type)) return "button";
        if (el.type === "password") return "password";
        return el.type === "search" ? "searchbox" : "textbox";
      default: return el.isContentEditable ? "textbox" : el.tagName.toLowerCase();
    }
  }

  function name_of(el) {
    const label = el.getAttribute("aria-label");
    if (label) return cut(squeeze(label), NAME_CHARS);
    const by = el.getAttribute("aria-labelledby");
    if (by) {
      const text = by.split(/\s+/).map(id => document.getElementById(id)).filter(Boolean).map(n => n.textContent).join(" ");
      if (squeeze(text)) return cut(squeeze(text), NAME_CHARS);
    }
    if (el.labels && el.labels.length) return cut(squeeze(el.labels[0].textContent || ""), NAME_CHARS);
    if (el.tagName === "INPUT" && ["submit", "button", "reset"].includes(el.type)) return cut(squeeze(el.value), NAME_CHARS);
    const text = squeeze(el.tagName === "SELECT" || el.isContentEditable ? "" : el.innerText || el.textContent || "");
    if (text) return cut(text, NAME_CHARS);
    const img = el.querySelector && el.querySelector("img[alt]");
    const other = el.getAttribute("placeholder") || el.getAttribute("title") || (img && img.getAttribute("alt")) || el.getAttribute("name") || "";
    return cut(squeeze(other), NAME_CHARS);
  }

  function value_of(el) {
    if (el.tagName === "SELECT") {
      const picked = el.selectedOptions && el.selectedOptions[0];
      return picked ? cut(squeeze(picked.textContent || ""), VALUE_CHARS) : "";
    }
    if (el.tagName === "TEXTAREA" || (el.tagName === "INPUT" && TEXT_INPUTS.has(el.type))) {
      if (el.type === "password") return el.value ? "(hidden)" : "";
      return cut(squeeze(el.value || ""), VALUE_CHARS);
    }
    if (el.isContentEditable) return cut(squeeze(el.innerText || ""), VALUE_CHARS);
    return "";
  }

  function short_href(el) {
    try {
      const url = new URL(el.href, location.href);
      if (url.protocol === "javascript:") return "";
      return url.origin === location.origin ? url.pathname + url.search + url.hash : url.href;
    } catch (e) {
      return "";
    }
  }

  // ---------- Acting ----------

  function element(ref) {
    const el = document.querySelector("[" + REF + "=\"" + Number(ref) + "\"]");
    if (!el) throw new Error("Element " + ref + " is no longer on the page. Read the page again.");
    return el;
  }

  function click(ref) {
    const el = element(ref);
    el.scrollIntoView({ block: "center", inline: "center" });
    if (typeof el.focus === "function") el.focus({ preventScroll: true });
    el.click();
    return { detail: "Clicked " + label(el) + "." };
  }

  // A click at a spot of the view, given as fractions of it, as the
  // pointer would make it there: for working while Chrome stays behind.
  function click_at(across, down) {
    const x = across * window.innerWidth;
    const y = down * window.innerHeight;
    const el = document.elementFromPoint(x, y);
    if (!el) throw new Error("Nothing on the page is at that spot.");
    const init = { bubbles: true, cancelable: true, composed: true, view: window, clientX: x, clientY: y, button: 0 };
    el.dispatchEvent(new PointerEvent("pointerdown", Object.assign({ pointerId: 1, isPrimary: true }, init)));
    el.dispatchEvent(new MouseEvent("mousedown", Object.assign({ detail: 1, buttons: 1 }, init)));
    if (typeof el.focus === "function") el.focus({ preventScroll: true });
    el.dispatchEvent(new PointerEvent("pointerup", Object.assign({ pointerId: 1, isPrimary: true }, init)));
    el.dispatchEvent(new MouseEvent("mouseup", Object.assign({ detail: 1 }, init)));
    el.dispatchEvent(new MouseEvent("click", Object.assign({ detail: 1 }, init)));
    return { detail: "Clicked " + label(el) + "." };
  }

  function type(ref, text, submit) {
    const el = element(ref);
    if (el.tagName === "INPUT" && el.type === "password") throw new Error("Thingy does not type passwords. Ask the user to enter it.");
    el.scrollIntoView({ block: "center" });
    if (typeof el.focus === "function") el.focus({ preventScroll: true });

    if (el.tagName === "SELECT") {
      const option = Array.from(el.options).find(o => squeeze(o.textContent || "") === text || o.value === text);
      if (!option) throw new Error("Element " + ref + " has no option " + JSON.stringify(text) + ".");
      el.value = option.value;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    } else if (el.tagName === "INPUT" || el.tagName === "TEXTAREA") {
      // Through the prototype's setter, so pages built with React see the change.
      const proto = el.tagName === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, "value").set;
      setter.call(el, text);
      el.dispatchEvent(new InputEvent("input", { bubbles: true, data: text, inputType: "insertText" }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    } else if (el.isContentEditable) {
      const range = document.createRange();
      range.selectNodeContents(el);
      const selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      if (!document.execCommand("insertText", false, text)) el.textContent = text;
    } else {
      throw new Error("Element " + ref + " is not a field. Read the page again for one.");
    }

    if (submit) press_return(el);
    return { detail: "Typed " + text.length + " characters in " + label(el) + (submit ? " and pressed Return." : ".") };
  }

  function press_return(el) {
    const init = { key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true };
    const down = el.dispatchEvent(new KeyboardEvent("keydown", init));
    el.dispatchEvent(new KeyboardEvent("keypress", init));
    el.dispatchEvent(new KeyboardEvent("keyup", init));
    if (down && el.form && el.tagName === "INPUT") {
      if (typeof el.form.requestSubmit === "function") el.form.requestSubmit();
      else el.form.submit();
    }
  }

  function label(el) {
    const name = name_of(el);
    return role_of(el) + (name ? " \"" + name + "\"" : "");
  }

  // ---------- Text ----------

  function squeeze(text) {
    return String(text).replace(/\s+/g, " ").trim();
  }

  function cut(text, max) {
    return text.length > max ? text.slice(0, max - 3) + "..." : text;
  }

  // Last, so the prototype methods above are set before anything runs.
  try {
    switch (request.op) {
      case "probe": return answer({ detail: "ready" });
      case "read": return answer(read(request.max_chars));
      case "find": return answer(find(request.selector, request.max));
      case "click": return answer(click(request.element));
      case "click_at": return answer(click_at(request.across, request.down));
      case "type": return answer(type(request.element, request.text, request.submit));
      default: return answer({ error: "unknown request " + request.op });
    }
  } catch (e) {
    return answer({ error: String(e && e.message || e) });
  }
})
