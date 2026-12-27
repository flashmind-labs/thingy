// The chat's page in the server's browser, live in the side panel. The user watches the assistant
// use it, and takes it over to sign in; the pictures come from the server and
// clicks and keys go back.
import { useCallback, useEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type PointerEvent } from "react";
import { useStore } from "zustand";
import { Channel, invoke } from "../ui/tauri.ts";
import { modifiers, OPENING, pageSize, seen, sendsKey, type BrowserAct, type BrowserPanel, type BrowserView } from "./browser-state.ts";
import { chatModels } from "./model.ts";

/// The pointer moves the page is sent, at most one in this many ms.
const MOVE_MS = 33;
/// How long the panel's size rests before the page takes it.
const SIZE_MS = 250;

const send = (act: BrowserAct) => { invoke("browser_input", { act }).catch(() => {}); };

async function picture(jpeg: string): Promise<ImageBitmap> {
  return createImageBitmap(new Blob([Uint8Array.from(atob(jpeg), char => char.charCodeAt(0))], { type: "image/jpeg" }));
}

/// The browser, from when this shows until it goes; `setUrl` hears the address.
export function BrowserPage({ setUrl }: { setUrl(url: string): void }) {
  const [panel, setPanel] = useState<BrowserPanel>(OPENING);
  const [attempt, setAttempt] = useState(0);
  /// The chat whose page shows; a new one has none until its first message.
  const session = useStore(chatModels, chat => chat.session);
  const canvas = useRef<HTMLCanvasElement>(null), stage = useRef<HTMLDivElement>(null), keys = useRef<HTMLTextAreaElement>(null);
  /// The page's own size, which points are sent in.
  const page = useRef({ width: 1, height: 1 });
  const moved = useRef(0);

  useEffect(() => {
    let active = true;
    const channel = new Channel<BrowserView>();
    const draw = async (view: Extract<BrowserView, { kind: "frame" }>) => {
      try {
        const image = await picture(view.jpeg);
        const target = canvas.current;
        if (active && target) {
          page.current = { width: view.width, height: view.height };
          if (target.width !== image.width) target.width = image.width;
          if (target.height !== image.height) target.height = image.height;
          target.getContext("2d")?.drawImage(image, 0, 0);
        }
        image.close();
      } finally {
        // The next picture comes only after this, so a slow window skips some.
        if (active) send({ kind: "drawn", seq: view.seq });
      }
    };
    channel.onmessage = view => {
      if (!active) return;
      setPanel(before => seen(before, view));
      if (view.kind === "frame") draw(view).catch(e => console.warn("drawing the browser:", e));
    };
    setPanel(OPENING);
    invoke("browser_watch", { session, onEvent: channel }).catch(() => {
      if (active) setPanel(before => seen(before, { kind: "failed", message: "Could not show the browser." }));
    });
    return () => { active = false; invoke("browser_unwatch").catch(() => {}); };
  }, [attempt, session]);

  useEffect(() => setUrl(panel.url), [panel.url, setUrl]);
  const live = panel.phase.kind === "live", has = live && panel.user;
  useEffect(() => { if (has) keys.current?.focus({ preventScroll: true }); }, [has]);

  // The page takes the panel's shape, once a page is open to take it.
  const open = panel.url !== "";
  useEffect(() => {
    const box = stage.current;
    if (!box || !open) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const watcher = new ResizeObserver(() => {
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        const { clientWidth, clientHeight } = box;
        if (clientWidth > 0 && clientHeight > 0) send({ kind: "size", ...pageSize(clientWidth, clientHeight) });
      }, SIZE_MS);
    });
    watcher.observe(box);
    return () => { watcher.disconnect(); if (timer !== null) clearTimeout(timer); };
  }, [open]);

  const at = (event: { clientX: number; clientY: number }) => {
    const box = canvas.current?.getBoundingClientRect();
    if (!box || !box.width || !box.height) return { x: 0, y: 0 };
    return { x: (event.clientX - box.x) * page.current.width / box.width, y: (event.clientY - box.y) * page.current.height / box.height };
  };
  const press = (kind: "pointer_down" | "pointer_up") => (event: PointerEvent<HTMLCanvasElement>) => {
    if (!has || event.button === 1) return;
    event.preventDefault();
    if (kind === "pointer_down") event.currentTarget.setPointerCapture(event.pointerId);
    keys.current?.focus({ preventScroll: true });
    send({ kind, ...at(event), right: event.button === 2, clicks: clicksOf(kind, event) });
  };
  const move = (event: PointerEvent<HTMLCanvasElement>) => {
    if (!has || event.timeStamp - moved.current < MOVE_MS) return;
    moved.current = event.timeStamp;
    send({ kind: "pointer_move", ...at(event) });
  };

  // React's own wheel listener is passive, so it could not keep the panel still.
  const wheel = useCallback((event: WheelEvent) => {
    event.preventDefault();
    send({ kind: "wheel", ...at(event), dx: event.deltaX, dy: event.deltaY });
  }, []);
  useEffect(() => {
    const target = canvas.current;
    if (!target || !has) return;
    target.addEventListener("wheel", wheel, { passive: false });
    return () => target.removeEventListener("wheel", wheel);
  }, [has, wheel]);

  const type = () => {
    const field = keys.current;
    if (!field?.value) return;
    send({ kind: "text", text: field.value });
    field.value = "";
  };
  const key = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || !sendsKey(event)) return;
    event.preventDefault();
    const pressed = { key: event.key, code: event.code, modifiers: modifiers(event) };
    send({ kind: "key_down", ...pressed });
    send({ kind: "key_up", ...pressed });
  };
  const paste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    event.preventDefault();
    // A copied password often ends in a line break, which would send the form.
    const text = event.clipboardData.getData("text/plain").replace(/[\r\n]+$/, "");
    if (text) send({ kind: "text", text });
  };

  return <div className="cc-beside-body cc-browser">
    {live && <div className="cc-browser-bar">
      <span role="status">{panel.user ? "You have the browser. The assistant waits." : "The assistant has the browser."}</span>
      <button type="button" className={panel.user ? "dbtn pri" : "dbtn"} onClick={() => send({ kind: panel.user ? "hand_back" : "take_over" })}>{panel.user ? "Done" : "Take over"}</button>
    </div>}
    <div ref={stage} className="cc-browser-stage">
      <canvas ref={canvas} hidden={!live} role="img" aria-label="The page in the assistant's browser" data-user={has ? "" : undefined}
        onPointerDown={press("pointer_down")} onPointerUp={press("pointer_up")} onPointerMove={move} onContextMenu={event => event.preventDefault()} />
      {/* Holds the keyboard, and Escape with it, while the user has the browser. */}
      {has && <textarea ref={keys} className="cc-browser-keys" aria-label="Type in the page" data-keeps-escape="" autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
        onInput={event => { if (!(event.nativeEvent instanceof InputEvent && event.nativeEvent.isComposing)) type(); }} onCompositionEnd={type} onKeyDown={key} onPaste={paste} />}
      {!live && <Waiting panel={panel} again={() => setAttempt(n => n + 1)} />}
    </div>
  </div>;
}

/// Clicks in a row at one place: pointer events do not count them.
let last = { at: 0, x: 0, y: 0, clicks: 0 };
function clicksOf(kind: "pointer_down" | "pointer_up", event: PointerEvent): number {
  if (kind === "pointer_down") {
    const near = event.timeStamp - last.at < 400 && Math.hypot(event.clientX - last.x, event.clientY - last.y) < 6;
    last = { at: event.timeStamp, x: event.clientX, y: event.clientY, clicks: near ? Math.min(last.clicks + 1, 3) : 1 };
  }
  return Math.max(last.clicks, 1);
}

function Waiting({ panel, again }: { panel: BrowserPanel; again(): void }) {
  const { phase } = panel;
  switch (phase.kind) {
    case "live": return null;
    case "opening": return <div className="dmuted dcenter dfill cc-beside-note" role="status">Opening the browser</div>;
    case "closed": return <div className="dmuted dcenter dfill cc-beside-note" role="status">No page is open in this chat. Ask Thingy to open one, and it shows here.</div>;
    case "stopped": return <div className="dmuted dcenter dfill cc-beside-note" role="alert"><div>{phase.message}{phase.again && <p><button type="button" className="dbtn" onClick={again}>Try again</button></p>}</div></div>;
  }
}
