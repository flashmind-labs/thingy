// Sandboxed inline visuals in chat replies: Mermaid diagrams (rendered through
// one persistent worker), 2D SVG drawings, and interactive Three.js 3D scenes.
import { createElement, type SyntheticEvent } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { pushLayer } from "../ui/escape.ts";
import { skinChanged } from "../ui/skin.ts";
import { invoke } from "../ui/tauri.ts";
import { notice, saveUrl } from "./media.ts";
import { loadSceneFiles } from "./scene-files.ts";

type VisualFormat = "mermaid" | "svg" | "3d";

interface Diagram {
  frame: HTMLIFrameElement;
  source: string;
  format: VisualFormat;
  expanded: boolean;
  worker?: boolean;
  fallback?: HTMLElement;
  timer?: ReturnType<typeof setTimeout>;
  /// Lets go of the model files a 3D scene shows.
  release: () => void;
}
interface Rendered { svg?: string; failed?: boolean }
const diagrams = new Map<HTMLIFrameElement, Diagram>();
const cache = new Map<string, Rendered>();
const waiting = new Map<string, Set<HTMLElement>>();
let worker: Diagram | null = null;
let working = false;
const dialogScope = createDocumentScope<"dialog">();
let dialog: HTMLDialogElement | null = null;
let returnFocus: HTMLElement | null = null;
let leaveLayer: (() => void) | null = null;

function close() {
  if (!dialog) return;
  dialog.close(); dialogScope.remove(["dialog"]); dialog = null;
  leaveLayer?.(); leaveLayer = null;
  returnFocus?.focus(); returnFocus = null;
}

function dialogLabel(format: VisualFormat): string {
  if (format === "3d") return "3D scene";
  if (format === "svg") return "Drawing";
  return "Diagram";
}

function frameTitle(format: VisualFormat, isWorker: boolean): string {
  if (isWorker) return "Diagram renderer";
  if (format === "3d") return "3D scene";
  if (format === "svg") return "SVG drawing";
  return "Mermaid diagram";
}

function expand(source: string, format: VisualFormat) {
  if (dialog) close();
  returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  dialogScope.set([{ slot: "dialog", host: document.body, content: createElement("dialog", {
    "aria-label": dialogLabel(format),
    className: "dexpand",
    ref: (element: HTMLDialogElement | null) => { dialog = element; },
    onCancel: (event: SyntheticEvent<HTMLDialogElement>) => { event.preventDefault(); close(); },
    style: { width: "100vw", height: "100vh", maxWidth: "100vw", maxHeight: "100vh", margin: 0, padding: 0, border: 0, background: "var(--d-bg, #181818)" },
  }) }]);
  if (!dialog) return;
  const frame = makeFrame(source, format, true);
  frame.style.height = "100%";
  dialog.append(frame);
  dialog.showModal(); frame.focus();
  leaveLayer = pushLayer(close);
}

/// How far the window's own buttons reach in from the left (--chrome-inset),
/// which an expanded visual's header keeps clear of.
function chromeInset() {
  return parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--chrome-inset")) || 0;
}

function render(diagram: Diagram) {
  diagram.frame.contentWindow?.postMessage({
    kind: "thingy-diagram",
    action: "render",
    format: diagram.format,
    source: diagram.source,
    expanded: diagram.expanded,
    inset: diagram.expanded ? chromeInset() : 0,
    desktop: true,
    dark: getComputedStyle(document.documentElement).colorScheme === "dark",
    ...skinColors(diagram.format),
    ...(diagram.worker || diagram.format !== "mermaid" ? {} : cache.get(diagram.source)),
  }, "*");
}

/// Hands a 3D scene the model files it names, again when its frame loads again.
function giveFiles(diagram: Diagram) {
  const { release } = diagram;
  diagram.release = loadSceneFiles(
    diagram.source,
    id => invoke<string>("file_data", { id, name: `${id}.glb`, mime: "model/gltf-binary" }),
    file => diagram.frame.contentWindow?.postMessage({ kind: "thingy-diagram", action: "file", ...file }, "*"),
  );
  release();
}

/// The skin's colors as hex, since the renderer bakes them into SVG/WebGL.
/// Cached Mermaid drawings in another skin's colors are dropped when the skin changes.
interface Palette { page: string; bg: string; fg: string; muted: string; box: string; line: string; accent: string; red: string; yellow: string; green: string; blue: string }
let lastPalette = "";
function palette(): Palette {
  const probe = document.createElement("i");
  const context = document.createElement("canvas").getContext("2d");
  document.documentElement.append(probe);
  const hex = (name: string) => {
    probe.style.color = `var(${name})`;
    if (!context) return "";
    context.fillStyle = "#000000"; context.fillStyle = getComputedStyle(probe).color;
    return context.fillStyle;
  };
  const colors: Palette = { page: hex("--ink"), bg: hex("--surface"), fg: hex("--fg"), muted: hex("--muted"), box: hex("--elev"), line: hex("--border-hi"), accent: hex("--accent"),
    red: hex("--err"), yellow: hex("--warn"), green: hex("--ok"), blue: hex("--link") };
  probe.remove();

  const key = JSON.stringify(colors);
  if (key !== lastPalette) { lastPalette = key; cache.clear(); }

  return colors;
}

/// A 3D scene sits on a card; a diagram or drawing sits on the page itself.
function skinColors(format: VisualFormat) {
  const { page, red, yellow, green, blue, ...card } = palette();
  return { palette: format === "3d" ? card : { ...card, bg: page }, hues: { red, yellow, green, blue } };
}

function makeFrame(source: string, format: VisualFormat, expanded: boolean, fallback?: HTMLElement, isWorker = false) {
  const frame = document.createElement("iframe");
  frame.src = format === "3d" ? "diagrams/scene3d.html" : "diagrams/index.html";
  frame.title = frameTitle(format, isWorker);
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("referrerpolicy", "no-referrer");
  Object.assign(frame.style, { width: "100%", height: format === "3d" ? "380px" : "320px", display: "block", border: "0" });
  const diagram: Diagram = { frame, source, format, expanded, fallback, worker: isWorker, release: () => {} };

  if (isWorker) {
    frame.setAttribute("aria-hidden", "true"); frame.tabIndex = -1;
    Object.assign(frame.style, { position: "fixed", left: "-10000px", width: "800px", height: "600px", pointerEvents: "none" });
    worker = diagram;
  }

  frame.addEventListener("load", () => {
    render(diagram);
    if (format === "3d") giveFiles(diagram);
    diagram.timer = setTimeout(() => {
      if (!frame.isConnected) return;
      frame.dataset.drawn = "true";

      if (isWorker) finish({ failed: true }, true);
      else if (fallback && !fallback.hidden) {
        const error = document.createElement("p");
        error.textContent = format === "3d"
          ? "3D scene unavailable. Source is shown below."
          : format === "svg"
            ? "Drawing unavailable. Source is shown below."
            : "Diagram unavailable. Source is shown below.";
        frame.replaceWith(error);
      }
    }, 20000);
  });
  diagrams.set(frame, diagram);
  return frame;
}

function next() {
  if (working) return;

  for (const [source, elements] of waiting) {
    for (const element of elements) if (!element.isConnected) {
      elements.delete(element);
      delete element.dataset.diagram;
    }
    if (!elements.size) { waiting.delete(source); continue; }
    working = true;

    if (!worker) document.body.append(makeFrame(source, "mermaid", false, undefined, true));
    else {
      worker.source = source; render(worker);
      worker.timer = setTimeout(() => finish({ failed: true }, true), 20000);
    }

    break;
  }
}

function finish(result: Rendered, discard = false) {
  if (!worker || !working) return;
  clearTimeout(worker.timer);
  const source = worker.source;
  if (discard) { worker.frame.remove(); diagrams.delete(worker.frame); worker = null; }
  cache.set(source, result);
  if (cache.size > 16) cache.delete(cache.keys().next().value!);
  for (const pre of waiting.get(source) ?? []) {
    if (pre.isConnected) pre.before(makeFrame(source, "mermaid", false, pre));
    else delete pre.dataset.diagram;
  }
  waiting.delete(source); working = false; next();
}

function saveName(format: VisualFormat, mime: string): string {
  const ext = mime === "image/png" ? "png" : "svg";
  if (format === "3d") return `scene-3d.${ext}`;
  if (format === "svg") return `drawing.${ext}`;
  return `diagram.${ext}`;
}

addEventListener("message", event => {
  const diagram = [...diagrams.values()].find(d => d.frame.contentWindow === event.source);
  if (!diagram || !diagram.frame.isConnected) return;
  const data = event.data;
  if (data?.kind !== "thingy-diagram") return;

  if (diagram.worker) {
    if (data.source !== diagram.source) return;
    if (data.action === "rendered") finish(typeof data.svg === "string" && data.svg.length <= 4000000 ? { svg: data.svg } : { failed: true });
    else if (data.action === "error") finish({ failed: true });
    return;
  }

  if (data.action === "resize" && !diagram.expanded && Number.isFinite(data.height) && data.height > 0) {
    diagram.frame.style.height = `${Math.max(120, Math.min(700, data.height))}px`;
  } else if (data.action === "rendered" || data.action === "error") {
    clearTimeout(diagram.timer);
    diagram.frame.dataset.drawn = "true";
    if (diagram.fallback) diagram.fallback.hidden = true;
  } else if (data.action === "expand") expand(diagram.source, diagram.format);
  else if (data.action === "close") close();
  else if (data.action === "copy") {
    const label = diagram.format === "3d" ? "3D scene source" : diagram.format === "svg" ? "drawing source" : "diagram source";
    navigator.clipboard.writeText(diagram.source).then(() => notice(`Copied ${label}`), () => notice(`Could not copy ${label}`, { bad: true }));
  } else if ((data.action === "save" || data.action === "copy-image") && (data.mime === "image/svg+xml" || data.mime === "image/png")
    && typeof data.data === "string" && data.data.length <= 24000000 && /^[A-Za-z0-9+/]*={0,2}$/.test(data.data)) {
    if (data.action === "copy-image" && data.mime === "image/png") {
      const label = diagram.format === "3d" ? "3D scene image" : diagram.format === "svg" ? "drawing image" : "diagram image";
      void invoke("copy_diagram_image", { png: data.data }).then(() => notice(`Copied ${label}`), () => notice(`Could not copy ${label}`, { bad: true }));
    } else if (data.action === "save") {
      void saveUrl(`data:${data.mime};base64,${data.data}`, saveName(diagram.format, data.mime));
    }
  }
});

/// Live collections for each inline visual fence class; scanning costs only
/// the blocks present, not every DOM node a redraw touches.
const BLOCK_COLLECTIONS: readonly [VisualFormat, HTMLCollectionOf<Element>][] = [
  ["mermaid", document.getElementsByClassName("language-mermaid")],
  ["svg", document.getElementsByClassName("language-svg")],
  ["3d", document.getElementsByClassName("language-3d")],
];

function scan() {
  sweep();

  for (const [format, blocks] of BLOCK_COLLECTIONS) {
    for (const code of blocks) {
      const pre = code.parentElement;
      if (code.localName !== "code" || !(pre instanceof HTMLElement) || pre.localName !== "pre" || pre.dataset.diagram || pre.closest(".dcode-host, .oui-host")) continue;
      pre.dataset.diagram = "true";
      const source = code.textContent ?? "";

      if (format !== "mermaid") {
        pre.before(makeFrame(source, format, false, pre));
      } else if (cache.has(source)) {
        pre.before(makeFrame(source, "mermaid", false, pre));
      } else {
        const elements = waiting.get(source) ?? new Set<HTMLElement>();
        elements.add(pre); waiting.set(source, elements);
      }
    }
  }

  next();
}

/// Forgets frames a redraw removed; a block whose frame went shows its source and is found again.
/// A frame whose block a redraw replaced goes too, so the new block's frame is the only one.
function sweep() {
  for (const [frame, diagram] of diagrams) {
    if (diagram.fallback && !diagram.fallback.isConnected) frame.remove();
    if (frame.isConnected) continue;
    clearTimeout(diagram.timer); diagram.release(); diagrams.delete(frame);
    if (diagram.fallback) {
      delete diagram.fallback.dataset.diagram;
      diagram.fallback.hidden = false;
    }
  }
}

// A visual block not yet drawn plays a 1 ms animation (style.css) as it shows, so a new block
// costs one event, and the rest of the page's changes cost nothing.
document.addEventListener("animationstart", event => { if (event.animationName === "diagram-found") scan(); });
skinChanged.add(() => {
  if (!diagrams.size) return;
  const before = lastPalette;
  palette();
  if (before && lastPalette === before) return;
  for (const [frame, diagram] of diagrams) {
    if (diagram.expanded || diagram.format !== "mermaid") render(diagram);
    else if (diagram.fallback) frame.remove();
  }
  scan();
});
scan();
