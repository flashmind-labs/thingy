import { createContext, lazy, Suspense, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { flushSync } from "react-dom";
import { Icon } from "../ui/icons.tsx";
import { pushLayer } from "../ui/escape.ts";
import { MOBILE, WINDOWS } from "../ui/platform.ts";
import { skinChanged } from "../ui/skin.ts";
import { invoke } from "../ui/tauri.ts";
import { copyCodeText, copyPic, copyUrl, fileKind, fileSize, GONE, saveCodeText, savePic, savePicturesZip, saveSentFile, saveUrl, type SentFile, type ViewerPic } from "./media.ts";
import { codeDownloadName, countCodeLines, languageForExtension, languageLabel } from "./code-state.ts";
import { CodeStage } from "./code-view.tsx";
import { CANNOT_SHOW, extensionOf, HELD_FILE, isInteractivePage, pageTitle, PANEL_MIN, panelMax, panelWidth, swipeCloses, type FilePreview, type PanelContent } from "./panel-state.ts";
import { frameClicked, pageRequest, readPageTheme, type PageAnswer } from "../lists/dashboard-page-state.ts";
import { heldPage } from "../share/held-page.ts";
import { drawnHtml, loadHeldPicture } from "../share/other-text.ts";
import { dragHandle } from "../ui/drag.ts";
import { pickedWidth, pickWidth, sideColumn } from "./panel-room.ts";
import { BrowserPage } from "./browser-view.tsx";
import { EmailPage, useEmail } from "./reader-view.tsx";
import { offersImages, readerDate, type EmailRef } from "./reader-state.ts";
import { pictureName, ViewerImage } from "./viewer-view.tsx";
import { annotateSourceFor } from "./annotate-state.ts";
import { AnnotateOverlay } from "./annotate-view.tsx";
import { S } from "../bar/core.ts";
import { EMPTY_HIGHLIGHTS, openImageStudio, type HighlightHistory } from "./image-edits-state.ts";
import type { ModelCanvasConstraint } from "./image-edits-state.ts";
import { ImageEditBar, ImageHighlightOverlay, IterationsStrip, nextVersionBadge, useLiveIterations, type EditFlightState } from "./image-edit-view.tsx";

/// How far an arrow key moves the panel's edge.
const GRIP_STEP = 16;

/// The grip on the panel's left edge: dragged, moved with the arrow keys, reset
/// by a double-click. It sets `--panel-picked` on the window.
function PanelGrip({ panel }: { panel: RefObject<HTMLElement | null> }) {
  const grip = useRef<HTMLDivElement>(null);
  const [picked, setPicked] = useState(pickedWidth);

  useLayoutEffect(() => {
    const box = grip.current?.closest<HTMLElement>(".cwin");
    if (!box) return;
    box.toggleAttribute("data-panel-sized", picked !== null);
    if (picked !== null) box.style.setProperty("--panel-picked", `${picked}px`);
  }, [picked]);

  const side = () => {
    const box = grip.current?.closest<HTMLElement>(".cwin");
    return box ? sideColumn(box) : 0;
  };
  /// `width` within what the window has room for.
  const fitted = (width: number) => panelWidth(innerWidth, side(), width);
  const set = (width: number | null) => { setPicked(width); pickWidth(width); };

  useEffect(() => {
    const el = grip.current;
    if (!el) return;
    dragHandle(el, event => {
      const from = event.clientX, start = panel.current?.offsetWidth ?? PANEL_MIN;
      // Kept here: the last move and the release come before React renders.
      let width: number | null = null;
      el.classList.add("dragging");
      return {
        move: moved => { width = fitted(start + from - moved.clientX); setPicked(width); },
        end: () => { el.classList.remove("dragging"); if (width !== null) pickWidth(width); },
      };
    });
  }, []);

  return <div ref={grip} className="cc-panel-grip" role="separator" aria-orientation="vertical" aria-label="Resize the side panel" tabIndex={0}
    aria-valuenow={panelWidth(innerWidth, side(), picked)} aria-valuemin={PANEL_MIN} aria-valuemax={panelMax(innerWidth, side())}
    onDoubleClick={() => set(null)}
    onKeyDown={event => {
      const step = event.key === "ArrowLeft" ? GRIP_STEP : event.key === "ArrowRight" ? -GRIP_STEP : 0;
      if (!step) return;
      event.preventDefault();
      event.stopPropagation();
      set(fitted((panel.current?.offsetWidth ?? PANEL_MIN) + step));
    }} />;
}

const PdfPages = lazy(() => import("./pdf-view.tsx"));
const SheetPages = lazy(() => import("./sheet-view.tsx"));
const ModelStage = lazy(() => import("./model3d-view.tsx"));

interface Props {
  content: PanelContent;
  /// Changes when the panel turns to something else, which then fades in.
  identity: string;
  /// Whether it slides out.
  leaving: boolean;
  show(content: PanelContent): void;
  close(): void;
}

/// Whether the panel fills a computer's window, and what turns that on and off.
const FullScreen = createContext<{ full: boolean; toggle(): void }>({ full: false, toggle: () => {} });

export function SidePanel({ content, identity, leaving, show, close }: Props) {
  const panel = useRef<HTMLElement>(null);
  useSwipeAway(panel, close);
  // Opened again before it had slid out, it starts from its own place.
  useLayoutEffect(() => { if (!leaving) panel.current?.style.removeProperty("--slide"); }, [leaving]);
  const { full, moved, toggle } = useFullScreen(panel, leaving);
  // The chat's own keys, such as a digit that answers a question, stay out of
  // the panel; the app's shortcuts still work from it.
  const onKeyDown = (event: KeyboardEvent) => { if (!event.metaKey && !event.ctrlKey && !event.altKey) event.stopPropagation(); };

  return <aside ref={panel} id="side-panel" className={`cc-beside${full ? " full" : ""}${moved ? " moved" : ""}`} data-lights={!WINDOWS && !MOBILE ? "" : undefined} aria-label="Side panel" data-leaving={leaving ? "" : undefined} inert={leaving} onKeyDown={onKeyDown}>
    {!MOBILE && !full && <PanelGrip panel={panel} />}
    <FullScreen value={{ full, toggle }}><div className="cc-beside-page" key={identity}><Page content={content} show={show} close={close} /></div></FullScreen>
  </aside>;
}

function Page({ content, show, close }: Pick<Props, "content" | "show" | "close">) {
  switch (content.kind) {
    case "file": return <FilePage file={content.file} preview={content.preview} quiet={content.quiet} held={content.held} close={close} />;
    case "pictures": return <PicturesPage attachedAt={content.attachedAt ?? null} pictures={content.pictures} at={content.at} initialEditing={content.editing === true} rootKey={content.rootKey ?? null} turn={at => show({ ...content, at, editing: false })} close={close} />;
    case "browser": return <BrowserPanel quiet={content.quiet} close={close} />;
    case "code": return <CodePanel title={content.title} language={content.language} source={content.source} quiet={content.quiet} close={close} />;
    case "email": return <EmailPanel email={content.email} title={content.title} close={close} />;
  }
}

/// The panel's title, its buttons, and the one that closes it: an X on a computer, Back on a phone.
function Head({ title, about, close, quiet = false, children }: { title: string; about: string; close(): void; quiet?: boolean; children?: ReactNode }) {
  const button = useRef<HTMLButtonElement>(null), { full, toggle } = useContext(FullScreen);
  useLayoutEffect(() => { if (!quiet) button.current?.focus({ preventScroll: true }); }, []);
  const leave = <button ref={button} type="button" className="cc-beside-act" aria-label={MOBILE ? "Back" : "Close"} title={MOBILE ? "Back" : "Close"} onClick={close}>{MOBILE ? <BackIcon /> : <Icon name="x" />}</button>;

  return <header className="cc-beside-head" data-tauri-drag-region="">
    {MOBILE && leave}
    <span className="tt" data-tauri-drag-region=""><b title={title}>{title}</b>{about && <small>{about}</small>}</span>
    {children}
    {!MOBILE && <button type="button" className="cc-beside-act" aria-label={full ? "Exit full screen" : "Full screen"} title={full ? "Exit full screen" : "Full screen"} aria-pressed={full} onClick={toggle}><FullIcon full={full} /></button>}
    {!MOBILE && leave}
  </header>;
}

function BackIcon() {
  return <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M15 5l-7 7 7 7" /></svg>;
}

function OutIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M14 4h6v6M20 4l-9 9M18 14v6H4V6h6" /></svg>;
}

function FullIcon({ full }: { full: boolean }) {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={full ? "M20 10h-6V4M4 14h6v6M14 10l7-7M10 14l-7 7" : "M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7"} /></svg>;
}

function AnnotateIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" /></svg>;
}

function Act({ label, pressed, run, children }: { label: string; pressed?: boolean; run(): void; children: ReactNode }) {
  return <button type="button" className="cc-beside-act" aria-label={label} title={label} aria-pressed={pressed} onClick={run}>{children}</button>;
}

const Note = ({ children, alert = false }: { children: ReactNode; alert?: boolean }) => <div className="dmuted dcenter dfill cc-beside-note" role={alert ? "alert" : "status"}>{children}</div>;

// ---------- The server's browser ----------

function BrowserPanel({ quiet, close }: { quiet: boolean; close(): void }) {
  const [url, setUrl] = useState("");
  return <><Head title="Browser" about={url} close={close} quiet={quiet} /><BrowserPage setUrl={setUrl} /></>;
}

// ---------- Code artifacts ----------

function CodePanel({ title, language, source, quiet, close }: { title: string; language: string; source: string; quiet: boolean; close(): void }) {
  const [annotating, setAnnotating] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const lines = useMemo(() => countCodeLines(source), [source]);
  const about = `${languageLabel(language)} · ${lines} ${lines === 1 ? "line" : "lines"}`;
  const downloadName = useMemo(() => codeDownloadName(title, language), [title, language]);

  return <>
    <Head title={title} about={about} close={close} quiet={quiet}>
      <Act label="Annotate" pressed={annotating} run={() => setAnnotating(on => !on)}><AnnotateIcon /></Act>
      <Act label="Copy" run={() => copyCodeText(source)}><Icon name="copy" /></Act>
      <Act label="Save to Downloads" run={() => void saveCodeText(downloadName, source)}><Icon name="save" /></Act>
    </Head>
    <div ref={body} className="cc-beside-body">
      <CodeStage source={source} language={language} />
      {annotating && <AnnotateOverlay container={body} source={{ kind: "text", name: title }} onClose={() => setAnnotating(false)} />}
    </div>
  </>;
}

// ---------- Files ----------

type Loaded = { kind: "loading" } | { kind: "ready"; bytes: Uint8Array<ArrayBuffer> } | { kind: "failed"; message: string };

function FilePage({ file, preview, quiet, held, close }: { file: SentFile; preview: FilePreview | null; quiet: boolean; held: boolean; close(): void }) {
  const [loaded, setLoaded] = useState<Loaded>({ kind: "loading" });
  const [refused, setRefused] = useState<string | null>(null);
  const [annotating, setAnnotating] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const annotateSource = preview && annotateSourceFor(preview, file.name);

  useEffect(() => {
    setAnnotating(false);
    if (preview === null) return;
    let active = true;
    invoke<string>("file_data", { id: file.id, name: file.name, mime: file.mime || null }).then(data => {
      if (active) setLoaded({ kind: "ready", bytes: Uint8Array.from(atob(data), char => char.charCodeAt(0)) });
    }).catch(error => { if (active) setLoaded({ kind: "failed", message: String(error) === GONE ? GONE : "Could not open this file." }); });
    return () => { active = false; };
  }, [file.id, preview]);

  const openOutside = () => {
    setRefused(null);
    invoke("open_file", { id: file.id, name: file.name, mime: file.mime || null }).catch(error => setRefused(`Could not open it in another app. ${error}`));
  };
  const artifact = isInteractivePage(file, held);
  const title = artifact ? pageTitle(file.name) : file.name;
  const about = artifact ? "" : [fileKind(file), fileSize(file.size)].filter(Boolean).join(", ");

  return <>
    <Head title={title} about={about} close={close} quiet={quiet}>
      {loaded.kind === "ready" && annotateSource && <Act label="Annotate" pressed={annotating} run={() => setAnnotating(on => !on)}><AnnotateIcon /></Act>}
      {preview === "text" && loaded.kind === "ready" && <Act label="Copy" run={() => copyCodeText(new TextDecoder().decode(loaded.bytes))}><Icon name="copy" /></Act>}
      {!held && <Act label="Open in another app" run={openOutside}><OutIcon /></Act>}
      <Act label="Save to Downloads" run={() => void saveSentFile(file)}><Icon name="save" /></Act>
    </Head>
    {refused !== null && <div className="cc-beside-bad" role="alert">{refused}</div>}
    {preview === null && <Note>{HELD_FILE}</Note>}
    {preview !== null && loaded.kind === "loading" && <Note>Opening the file...</Note>}
    {loaded.kind === "failed" && <Note alert>{loaded.message}</Note>}
    {preview !== null && loaded.kind === "ready" && <div ref={body} className="cc-beside-body">
      <Suspense fallback={<Note>Opening the file...</Note>}><FileBody file={file} preview={preview} held={held} bytes={loaded.bytes} fail={message => setLoaded({ kind: "failed", message })} /></Suspense>
      {annotating && annotateSource && <AnnotateOverlay container={body} source={annotateSource} onClose={() => setAnnotating(false)} />}
    </div>}
  </>;
}

function FileBody({ file, preview, held, bytes, fail }: { file: SentFile; preview: FilePreview; held: boolean; bytes: Uint8Array<ArrayBuffer>; fail(message: string): void }) {
  switch (preview) {
    case "pdf": return <PdfPages bytes={bytes} fail={() => fail(held ? CANNOT_SHOW : "Could not show this PDF. Try opening it in another app.")} />;
    case "sheet": return <SheetPages bytes={bytes} extension={extensionOf(file)} held={held} />;
    case "model": return <ModelStage bytes={bytes} extension={extensionOf(file)} held={held} />;
    case "markdown": return <MarkdownPage bytes={bytes} held={held} />;
    case "page": return held ? <HeldPage file={file} bytes={bytes} /> : <WebPage file={file} bytes={bytes} />;
    case "text": return <CodeStage source={new TextDecoder().decode(bytes)} language={languageForExtension(extensionOf(file))} />;
  }
}

/// Markdown as the chat draws a reply. Rust cleans it; until it answers, or when it cannot, its text shows.
function MarkdownPage({ bytes, held }: { bytes: Uint8Array<ArrayBuffer>; held: boolean }) {
  const text = useMemo(() => new TextDecoder().decode(bytes), [bytes]);
  const [html, setHtml] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    invoke<string>("document_html", { text }).then(value => { if (active) setHtml(value); }, error => console.warn("drawing Markdown:", error));
    return () => { active = false; };
  }, [text]);
  const safe = useMemo(() => html === null ? null : drawnHtml(html, held ? "beside_shared" : "own"), [html, held]);
  if (safe === null) return <pre className="cc-beside-text" tabIndex={0}>{text}</pre>;

  return <div className="cc-beside-md" tabIndex={0} onClick={event => {
    if (loadHeldPicture(event.target)) return event.preventDefault();
    const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>("a[href]") : null;
    if (!link) return;
    event.preventDefault();
    if (/^(https?|mailto):/i.test(link.getAttribute("href") ?? "")) void invoke("open_url", { url: link.href }).catch(() => {});
  }}><div className="dcoderen agent md" dangerouslySetInnerHTML={{ __html: safe }} /></div>;
}

/// A page that can hold another person's text: as it is written, with no scripts and no way out.
function HeldPage({ file, bytes }: { file: SentFile; bytes: Uint8Array<ArrayBuffer> }) {
  const html = useMemo(() => heldPage(new TextDecoder().decode(bytes)), [bytes]);
  return <>
    <div className="cc-beside-hint">This page has no internet and no scripts here, as it can repeat a shared chat.</div>
    <iframe className="cc-beside-web" title={file.name} srcDoc={html} sandbox="" referrerPolicy="no-referrer" />
  </>;
}

type PageSource = { kind: "asking" } | { kind: "own"; src: string } | { kind: "still"; html: string };

/// A web page in a frame that reaches neither the app nor its commands. Where
/// a frame cannot be kept apart (`open_file_page` answers null) its scripts stay off.
function WebPage({ file, bytes }: { file: SentFile; bytes: Uint8Array<ArrayBuffer> }) {
  const [source, setSource] = useState<PageSource>({ kind: "asking" });
  const frame = useRef<HTMLIFrameElement | null>(null);
  useEffect(() => {
    let active = true;
    const still = () => { if (active) setSource({ kind: "still", html: new TextDecoder().decode(bytes) }); };
    invoke<string | null>("open_file_page", { id: file.id, name: file.name, mime: file.mime || null }).then(src => {
      if (src === null) still();
      else if (active) setSource({ kind: "own", src });
    }, still);
    return () => { active = false; };
  }, [file.id, bytes]);

  useEffect(() => {
    if (source.kind !== "own") return;
    let left = false;
    const post = (answer: PageAnswer) => { if (!left) frame.current?.contentWindow?.postMessage(answer, "*"); };
    const paint = () => { post({ kind: "thingy-theme", theme: readPageTheme() }); };
    const onMessage = (event: MessageEvent<unknown>) => {
      if (!frame.current || event.source !== frame.current.contentWindow) return;
      const request = pageRequest(event.data);
      switch (request?.kind) {
        case "thingy-ready":
          paint();
          break;
        case "thingy-open":
          if (frameClicked(frame.current)) invoke("open_url", { url: request.url }).catch(() => {});
          break;
        case "thingy-data":
        case "thingy-json":
          post({ kind: "thingy-answer", call: request.call, ok: false, error: "This view has no declared live queries." });
          break;
        case undefined:
          break;
      }
    };
    window.addEventListener("message", onMessage);
    skinChanged.add(paint);
    return () => {
      left = true;
      window.removeEventListener("message", onMessage);
      skinChanged.delete(paint);
    };
  }, [source]);

  const title = file.opens ? pageTitle(file.name) : file.name;
  const frameClass = `cc-beside-web${file.opens ? " artifact" : ""}`;
  switch (source.kind) {
    case "asking": return <Note>Opening the file...</Note>;
    case "own": return <iframe ref={frame} className={frameClass} title={title} src={source.src} sandbox="allow-scripts allow-forms" referrerPolicy="no-referrer" />;
    case "still": return <>
      {/<script/i.test(source.html) && <div className="cc-beside-hint">This page's scripts are off here. Open it in another app to use all of it.</div>}
      <iframe className={frameClass} title={title} srcDoc={source.html} sandbox="" referrerPolicy="no-referrer" />
    </>;
  }
}

// ---------- Pictures ----------

function PicturesPage({
  attachedAt,
  pictures: initialPictures,
  at: initialAt,
  initialEditing,
  rootKey,
  turn,
  close,
}: {
  attachedAt: number | null;
  pictures: ViewerPic[];
  at: number;
  initialEditing: boolean;
  rootKey: string | null;
  turn(at: number): void;
  close(): void;
}) {
  const live = useLiveIterations(initialPictures, initialAt, rootKey, turn);
  const { pictures, at } = live;
  const picture = pictures[at] ?? initialPictures[0], many = pictures.length > 1;
  const hasIterations = live.group !== null && live.group.iterations.length > 1;
  const [annotating, setAnnotating] = useState(false);
  const [editing, setEditing] = useState(initialEditing);
  const [comparing, setComparing] = useState(false);
  const [highlights, setHighlights] = useState<HighlightHistory>(EMPTY_HIGHLIGHTS);
  const [focusedRegionId, setFocusedRegionId] = useState<string | null>(null);
  const [modelConstraint, setModelConstraint] = useState<ModelCanvasConstraint | null>(null);
  const [flight, setFlight] = useState<EditFlightState | null>(null);
  const body = useRef<HTMLDivElement>(null);

  useEffect(() => { setEditing(initialEditing); }, [initialEditing]);
  useEffect(() => {
    setAnnotating(false);
    setComparing(false);
    setHighlights(EMPTY_HIGHLIGHTS);
    setFocusedRegionId(null);
  }, [at, live.activeIteration?.key]);

  const shownPic = comparing && live.compareIteration ? live.compareIteration.viewerPic : picture;
  const versionPart = live.activeIteration && hasIterations
    ? `${live.activeIteration.badge} (${at + 1} of ${pictures.length})`
    : (many ? `${at + 1} of ${pictures.length}` : "");
  const about = [versionPart, picture.file ? [fileKind(picture.file), picture.file.size ? fileSize(picture.file.size) : ""].filter(Boolean).join(", ") : ""].filter(Boolean).join(" · ");
  const save = () => { if (picture.file) void savePic(picture.file); else void saveUrl(picture.url, picture.name || "image"); };
  const copy = () => { if (picture.file) void copyPic(picture.file); else void copyUrl(picture.url); };
  const move = (by: 1 | -1) => { if (at + by >= 0 && at + by < pictures.length) live.selectIndex(at + by); };
  const toggleEdit = () => {
    if (!MOBILE && attachedAt === null && openImageStudio({
      pictures: [...pictures],
      at,
      rootKey: live.group?.rootKey ?? rootKey,
      chatSession: S.session,
    })) {
      close();
      return;
    }
    setComparing(false);
    setAnnotating(false);
    setEditing(on => !on);
  };
  const toggleAnnotate = () => {
    setComparing(false);
    setEditing(false);
    setAnnotating(on => !on);
  };

  return <div className="cc-beside-pictures" onKeyDown={event => {
    if (annotating || editing) return;
    if (event.key === "ArrowLeft") move(-1);
    else if (event.key === "ArrowRight") move(1);
  }}>
    <Head title={pictureName(picture)} about={about} close={close}>
      {attachedAt === null && <><Act label="Edit picture" pressed={editing} run={toggleEdit}><Icon name="highlight" size={14} /></Act>
      <Act label="Annotate" pressed={annotating} run={toggleAnnotate}><AnnotateIcon /></Act></>}
      {picture.file || picture.saves
        ? <><Act label="Copy" run={copy}><Icon name="copy" /></Act><Act label="Save to Downloads" run={save}><Icon name="save" /></Act></>
        : !picture.url.startsWith("data:") && <Act label="Open in browser" run={() => void invoke("open_url", { url: picture.url }).catch(() => {})}><OutIcon /></Act>}
      {pictures.length >= 2 && !hasIterations && <Act label="Download ZIP" run={() => void savePicturesZip(pictures)}><span style={{ fontSize: 10.5, fontWeight: 700 }}>ZIP</span></Act>}
    </Head>
    <div ref={body} className="cc-beside-body">
      <div className="cc-beside-picture">
        <ViewerImage key={comparing && live.compareIteration ? `cmp:${live.compareIteration.key}` : `${at}:${live.activeIteration?.key ?? ""}`} picture={shownPic} />
        {comparing && live.compareIteration && <span className="cc-cmp-pill" role="status">{`Comparing: ${live.compareIteration.badge}`}</span>}
      </div>
      {editing && <ImageHighlightOverlay container={body} history={highlights} setHistory={setHighlights} onFocusRegion={setFocusedRegionId} modelConstraint={modelConstraint} flight={flight} onClose={attachedAt !== null ? close : () => setEditing(false)} />}
      {annotating && <AnnotateOverlay container={body} source={{ kind: "picture", name: pictureName(picture) }} onClose={() => setAnnotating(false)} />}
    </div>
    {editing && <ImageEditBar
      attachedAt={attachedAt}
      container={body}
      picture={picture}
      iteration={live.activeIteration}
      nextBadge={nextVersionBadge(live.group)}
      history={highlights}
      setHistory={setHighlights}
      focusedRegionId={focusedRegionId}
      onModelConstraintChange={setModelConstraint}
      onFlightChange={setFlight}
      onSent={attachedAt !== null ? close : () => { if (MOBILE) close(); else live.markWaitingForNext(); }}
    />}
    {!hasIterations && picture.caption && <p className="cc-beside-caption">{picture.caption}</p>}
    {hasIterations && live.group && <IterationsStrip
      group={live.group}
      at={at}
      comparing={comparing}
      setComparing={on => { if (on) setEditing(false); setComparing(on); }}
      compareTarget={live.compareIteration}
      flight={flight}
      onSelect={index => live.selectIndex(index)}
    />}
    {!hasIterations && many && <div className="cc-beside-turn">
      <button type="button" className="dbtn" disabled={at === 0} onClick={() => move(-1)}>Previous</button>
      <button type="button" className="dbtn" disabled={at === pictures.length - 1} onClick={() => move(1)}>Next</button>
    </div>}
  </div>;
}

// ---------- Emails ----------

function EmailPanel({ email, title, close }: { email: EmailRef; title: string; close(): void }) {
  const [state, showImages] = useEmail(email);
  const subject = state.kind === "ready" ? state.email.subject || "(no subject)" : title;

  return <>
    <Head title={subject} about={state.kind === "ready" ? readerDate(state.email.date) : ""} close={close}>
      {offersImages(state) && <button type="button" className="dbtn" onClick={showImages}><Icon name="image" size={14} />Show images</button>}
    </Head>
    <div className="dreader"><EmailPage state={state} email={email} /></div>
  </>;
}

// ---------- Full screen ----------

/// How long it grows and shrinks, as `--panel-ms` in `window.css`.
const GROW: KeyframeAnimationOptions = { duration: 200, easing: "cubic-bezier(.2, .8, .2, 1)" };

/// The panel over the whole window and back. It is laid out once and uncovered
/// from its place, so a long page does not wrap anew on every frame. `moved` is
/// set from the first time on: then its entrance must not play again.
function useFullScreen(panel: RefObject<HTMLElement | null>, leaving: boolean) {
  const [full, setFull] = useState(false), [moved, setMoved] = useState(false);
  /// The panel's place beside the chat, as a clip of the window.
  const place = useRef("inset(0)");
  const shrinking = useRef<Animation | null>(null);
  const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

  const toggle = () => {
    const el = panel.current;
    if (!el || shrinking.current) return;

    if (!full) {
      const box = el.getBoundingClientRect();
      place.current = `inset(${box.top}px ${Math.max(0, innerWidth - box.right)}px ${innerHeight - box.bottom}px ${box.left}px round 14px)`;
      setMoved(true);
      setFull(true);
      return;
    }

    if (still()) return setFull(false);
    const shrink = shrinking.current = el.animate([{ clipPath: "inset(0)" }, { clipPath: place.current }], { ...GROW, fill: "forwards" });
    shrink.onfinish = () => {
      shrinking.current = null;
      flushSync(() => setFull(false));
      shrink.cancel();
    };
  };

  useLayoutEffect(() => {
    if (full && !still()) panel.current?.animate([{ clipPath: place.current }, { clipPath: "inset(0)" }], GROW);
  }, [full]);
  // Escape and Back leave full screen before they close the panel.
  const leave = useRef(toggle);
  leave.current = toggle;
  useEffect(() => full && !leaving ? pushLayer(() => leave.current()) : undefined, [full, leaving]);

  return { full, moved, toggle };
}

// ---------- Swiping it away ----------

/// On a phone the panel follows a finger that moves right, and closes when
/// let go far enough.
function useSwipeAway(panel: RefObject<HTMLElement | null>, close: () => void) {
  const leave = useRef(close);
  leave.current = close;

  useEffect(() => {
    const el = panel.current;
    if (!MOBILE || !el) return;
    let drag: { x: number; y: number; distance: number; moving: boolean } | null = null;

    const still = () => {
      drag = null;
      el.style.removeProperty("--slide");
    };
    const start = (event: TouchEvent) => {
      if (drag) return still();
      const touch = event.touches[0];
      if (event.touches.length !== 1 || ownsTouch(event.target) || scrolledSideways(event.target, el)) return;
      drag = { x: touch.clientX, y: touch.clientY, distance: 0, moving: false };
    };
    const move = (event: TouchEvent) => {
      if (!drag) return;
      if (event.touches.length !== 1) return still();
      const dx = event.touches[0].clientX - drag.x, dy = Math.abs(event.touches[0].clientY - drag.y);

      if (!drag.moving) {
        if (Math.max(dy, Math.abs(dx)) < 10) return;
        if (dx < dy * 1.6 || getSelection()?.isCollapsed === false) { drag = null; return; }
        drag.moving = true;
      }

      drag.distance = Math.max(0, dx);
      el.style.setProperty("--slide", `${drag.distance}px`);
    };
    const end = (event: TouchEvent) => {
      if (!drag) return;
      // It slides out from where the finger left it, so the offset stays.
      if (event.type === "touchend" && drag.moving && swipeCloses(drag.distance, el.offsetWidth)) {
        drag = null;
          leave.current();
      } else still();
    };

    el.addEventListener("touchstart", start, { passive: true });
    el.addEventListener("touchmove", move, { passive: true });
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", end);
    return () => {
      el.removeEventListener("touchstart", start);
      el.removeEventListener("touchmove", move);
      el.removeEventListener("touchend", end);
      el.removeEventListener("touchcancel", end);
    };
  }, [panel]);
}

/// Whether `target` turns or moves with the finger itself, such as a 3D model.
const ownsTouch = (target: EventTarget | null) => target instanceof Element && target.closest("[data-owns-touch], input[type=range]") !== null;

/// Whether a swipe right from `target` scrolls something back, such as a zoomed page.
function scrolledSideways(target: EventTarget | null, within: HTMLElement): boolean {
  for (let at = target instanceof Element ? target : null; at && at !== within; at = at.parentElement) {
    if (at.scrollLeft > 0 || (at instanceof HTMLImageElement && at.style.transform !== "")) return true;
  }
  return false;
}
