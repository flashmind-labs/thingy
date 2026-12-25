// A PDF's pages, one under the other. Loaded with the first PDF opened, as
// PDF.js is large.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { getDocument, GlobalWorkerOptions, type PDFDocumentProxy, type RenderTask } from "pdfjs-dist/legacy/build/pdf.mjs";
import { usePageZoom } from "./page-zoom.ts";

// `build.mjs` copies these next to the app's pages.
const asset = (path: string) => new URL(`pdf/${path}`, document.baseURI).href;
GlobalWorkerOptions.workerSrc = asset("worker.js");

/// The most pixels a page is drawn with: phones refuse larger canvases.
const MAX_PIXELS = 16_000_000;

interface Size { width: number; height: number }
interface Opened { document: PDFDocumentProxy; first: Size }

export default function PdfPages({ bytes, fail }: { bytes: Uint8Array<ArrayBuffer>; fail(): void }) {
  const [opened, setOpened] = useState<Opened | null>(null);
  const failed = useRef(fail);
  failed.current = fail;

  useEffect(() => {
    let active = true;
    // PDF.js hands the bytes to its worker, which empties them here.
    const task = getDocument({ data: bytes.slice(), cMapUrl: asset("cmaps/"), standardFontDataUrl: asset("standard_fonts/"), wasmUrl: asset("wasm/"), iccUrl: asset("iccs/") });
    const open = async () => {
      const document = await task.promise, viewport = (await document.getPage(1)).getViewport({ scale: 1 });
      if (active) setOpened({ document, first: { width: viewport.width, height: viewport.height } });
    };
    open().catch(error => {
      if (!active) return;
      console.warn("opening a PDF:", error);
      failed.current();
    });
    return () => { active = false; void task.destroy(); };
  }, [bytes]);

  if (!opened) return <div className="dmuted dcenter dfill cc-beside-note" role="status">Opening the file...</div>;
  return <Pages {...opened} />;
}

function Pages({ document, first }: Opened) {
  const box = useRef<HTMLDivElement>(null), zoom = usePageZoom(box);
  const [width, setWidth] = useState(0);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setWidth(el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  return <div ref={box} className="cc-pdf" tabIndex={0} role="document" aria-label={`PDF, ${document.numPages} ${document.numPages === 1 ? "page" : "pages"}`}>
    <div className="cc-pdf-pages">{Array.from({ length: document.numPages }, (_, index) => <PdfPage key={index} document={document} number={index + 1} first={first} width={width * zoom} box={box} />)}</div>
  </div>;
}

/// One page, drawn while it is near the screen and dropped when far, so a
/// long PDF does not fill the memory. Until drawn it takes the first page's shape.
function PdfPage({ document, number, first, width, box }: { document: PDFDocumentProxy; number: number; first: Size; width: number; box: React.RefObject<HTMLDivElement | null> }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [near, setNear] = useState(false), [size, setSize] = useState(first);

  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const observer = new IntersectionObserver(entries => setNear(entries.at(-1)?.isIntersecting ?? false), { root: box.current, rootMargin: "100% 0px" });
    observer.observe(el);
    return () => observer.disconnect();
  }, [box]);

  useEffect(() => {
    const el = canvas.current;
    if (!el || width === 0) return;
    if (!near) { el.width = el.height = 0; return; }
    let active = true, task: RenderTask | null = null;

    const draw = async () => {
      const page = await document.getPage(number), natural = page.getViewport({ scale: 1 });
      if (!active) return;
      setSize(current => current.width === natural.width && current.height === natural.height ? current : { width: natural.width, height: natural.height });

      const wanted = width / natural.width * devicePixelRatio, most = Math.sqrt(MAX_PIXELS / (natural.width * natural.height));
      const viewport = page.getViewport({ scale: Math.min(wanted, most) });
      // Drawn aside first, so a page zoomed again does not blink white.
      const sheet = window.document.createElement("canvas");
      sheet.width = Math.floor(viewport.width);
      sheet.height = Math.floor(viewport.height);
      task = page.render({ canvas: sheet, viewport });
      await task.promise;
      if (!active) return;
      el.width = sheet.width;
      el.height = sheet.height;
      el.getContext("2d")?.drawImage(sheet, 0, 0);
      el.dataset.drawn = "";
    };
    draw().catch(error => { if (active) console.warn(`drawing page ${number} of a PDF:`, error); });
    return () => { active = false; task?.cancel(); };
  }, [document, number, near, width]);

  return <canvas ref={canvas} role="img" aria-label={`Page ${number}`} style={{ aspectRatio: `${size.width} / ${size.height}` }} />;
}
