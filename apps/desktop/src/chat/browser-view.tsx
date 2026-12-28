// The chat's page in the server's browser, live in the side panel. The user watches the assistant
// use it, and takes it over to sign in; the pictures come from the server and
// clicks and keys go back. On a phone a finger does both (`browser-touch.ts`).
import { useCallback, useEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type PointerEvent } from "react";
import { flushSync } from "react-dom";
import { useStore } from "zustand";
import { Icon } from "../ui/icons.tsx";
import { MOBILE } from "../ui/platform.ts";
import { Channel, invoke } from "../ui/tauri.ts";
import { followFinger } from "./browser-touch.ts";
import { edits, liftFor, modifiers, OPENING, pageSize, seen, sendsKey, type BrowserAct, type BrowserPanel, type BrowserView, type PageAct, type TypesInto } from "./browser-state.ts";
import { chatModels } from "./model.ts";

/// The pointer moves the page is sent, at most one in this many ms.
const MOVE_MS = 33;
/// How long the panel's size rests before the page takes it.
const SIZE_MS = 250;
/// How long after a tap the page is asked what it is in, and again when it was nothing yet.
const ASK_MS = [120, 500];
/// What a phone's hidden field starts with, so its keyboard has something to erase. A longer
/// run of spaces goes whole when a suggestion replaces the word after it.
const PAD = " ";
/// Keeps the phone from offering to save the password: it is for the page, not the app.
const NOT_SAVED = "one-time-code";
/// The field starts again before it gets this long.
const LONG = 400;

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
  const canvas = useRef<HTMLCanvasElement>(null), stage = useRef<HTMLDivElement>(null), keys = useRef<HTMLTextAreaElement & HTMLInputElement>(null);
  /// The page's own size, which points are sent in.
  const page = useRef({ width: 1, height: 1 });
  const moved = useRef(0);
  /// The room the page has with no keyboard up, and where in it the last tap was.
  const room = useRef({ width: 0, height: 0 }), tapped = useRef(0);
  /// Counts taps, so only the last one asks for a keyboard.
  const taps = useRef(0);
  /// Whether a phone's keyboard is up for the page.
  const [typing, setTyping] = useState(false);
  /// The kind of field it types into. A keyboard learns nothing from a password.
  const [into, setInto] = useState<Exclude<TypesInto, "nothing">>("text");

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
          target.style.setProperty("--shape", String(view.width / view.height));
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

  /// What went wrong with a reload or the like, until the next one.
  const [trouble, setTrouble] = useState("");
  /// What the server does with the page now, null for nothing.
  const [doing, setDoing] = useState<PageAct | null>(null);
  const use = async (act: PageAct) => {
    setTrouble("");
    setDoing(act);
    try { await invoke("browser_page", { session, act }); }
    catch (error) { setTrouble(typeof error === "string" ? error : "The browser did not do that. Try again."); }
    finally { setDoing(null); }
  };
  useEffect(() => setTrouble(""), [session, panel.phase.kind]);

  useEffect(() => setUrl(panel.url), [panel.url, setUrl]);
  const live = panel.phase.kind === "live", has = live && panel.user;
  useEffect(() => { if (has && !MOBILE) keys.current?.focus({ preventScroll: true }); }, [has]);

  // The page takes the panel's shape, once a page is open to take it.
  const open = panel.url !== "";
  useEffect(() => {
    const box = stage.current;
    if (!box || !open) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const watcher = new ResizeObserver(() => {
      if (timer !== null) clearTimeout(timer);
      // A keyboard covers the page instead of making it shorter: the page keeps its
      // layout, and moves up to show what was tapped. It can come in steps.
      const { clientWidth: width, clientHeight: height } = box, full = room.current;
      if (MOBILE && document.activeElement === keys.current && width === full.width && height < full.height) {
        box.style.setProperty("--full", `${full.height}px`);
        box.style.setProperty("--lift", String(liftFor(tapped.current, full.height, height)));
        return;
      }
      box.style.removeProperty("--full");
      box.style.removeProperty("--lift");
      room.current = { width, height };
      timer = setTimeout(() => {
        const { clientWidth, clientHeight } = box;
        if (clientWidth > 0 && clientHeight > 0) send({ kind: "size", ...pageSize(clientWidth, clientHeight, MOBILE) });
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
    if (MOBILE || !has || event.button === 1) return;
    event.preventDefault();
    if (kind === "pointer_down") event.currentTarget.setPointerCapture(event.pointerId);
    keys.current?.focus({ preventScroll: true });
    send({ kind, ...at(event), right: event.button === 2, clicks: clicksOf(kind, event) });
  };
  const move = (event: PointerEvent<HTMLCanvasElement>) => {
    if (MOBILE || !has || event.timeStamp - moved.current < MOVE_MS) return;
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

  /// Opens a phone's keyboard, from a tap or once the page said it is in a field.
  const openKeyboard = (next: Exclude<TypesInto, "nothing">) => {
    // Each kind is a field of its own, as a keyboard keeps treating one that held a password so.
    flushSync(() => setInto(next));
    const field = keys.current;
    if (!field) return;
    pad(field);
    field.focus({ preventScroll: true });
  };
  const tap = async (event: globalThis.PointerEvent) => {
    const point = at(event), top = stage.current?.getBoundingClientRect().top ?? 0, tap = ++taps.current;
    const lift = Number(stage.current?.style.getPropertyValue("--lift") || 0);
    tapped.current = event.clientY - top + lift;
    const clicks = clicksOf("pointer_down", event);
    send({ kind: "pointer_move", ...point });
    send({ kind: "pointer_down", ...point, right: false, clicks });
    send({ kind: "pointer_up", ...point, right: false, clicks });

    for (const wait of ASK_MS) {
      await new Promise(resolve => setTimeout(resolve, wait));
      if (tap !== taps.current) return;
      const focus = await invoke<TypesInto>("browser_field", { session }).catch((): TypesInto => "nothing");
      if (tap !== taps.current) return;
      if (focus !== "nothing") return openKeyboard(focus);
    }
    keys.current?.blur();
  };
  const finger = useRef(tap);
  finger.current = tap;
  useEffect(() => {
    const target = canvas.current;
    if (!MOBILE || !target || !has) return;
    const leave = followFinger(target, {
      tap: event => { void finger.current(event); },
      scroll: (from, dx, dy) => {
        const box = target.getBoundingClientRect(), scale = box.width ? page.current.width / box.width : 1;
        send({ kind: "wheel", ...at(from), dx: dx * scale, dy: dy * scale });
      },
    });
    return () => { taps.current++; leave(); };
  }, [has]);

  /// What a phone's field held when the page last had all of it.
  const held = useRef(PAD);
  const pad = (field: HTMLInputElement) => {
    field.value = held.current = PAD;
    field.setSelectionRange(PAD.length, PAD.length);
  };
  const typeOnPhone = (composing: boolean) => {
    const field = keys.current;
    if (!field) return;
    const { erased, text } = edits(held.current, field.value);
    held.current = field.value;
    for (let n = 0; n < erased; n++) for (const kind of ["key_down", "key_up"] as const) send({ kind, key: "Backspace", code: "Backspace", modifiers: 0 });
    if (text) send({ kind: "text", text });
    if (composing) return;

    // Only once the keyboard is done with this edit: until then it puts the cursor back.
    setTimeout(() => {
      if (field === keys.current && (field.value.length < PAD.length || field.value.length > LONG)) pad(field);
    });
  };

  const type = () => {
    const field = keys.current;
    if (!field?.value) return;
    send({ kind: "text", text: field.value });
    field.value = "";
  };
  const key = (event: KeyboardEvent<HTMLElement>) => {
    if (event.nativeEvent.isComposing || !sendsKey(event)) return;
    event.preventDefault();
    const pressed = { key: event.key, code: event.code, modifiers: modifiers(event) };
    send({ kind: "key_down", ...pressed });
    send({ kind: "key_up", ...pressed });
  };
  const paste = (event: ClipboardEvent<HTMLElement>) => {
    event.preventDefault();
    // A copied password often ends in a line break, which would send the form.
    const text = event.clipboardData.getData("text/plain").replace(/[\r\n]+$/, "");
    if (text) send({ kind: "text", text });
  };

  return <div className="cc-beside-body cc-browser">
    {live && <div className="cc-browser-bar">
      <span role="status">{trouble ? trouble : panel.user ? "You have the browser. The assistant waits." : "The assistant has the browser."}</span>
      <div>
        {/* A page can hide its fields from the app, so the keyboard has a button too. */}
        {MOBILE && has && <button type="button" className="dbtn" aria-label="Keyboard" aria-pressed={typing} onMouseDown={event => event.preventDefault()} onClick={() => { if (typing) keys.current?.blur(); else openKeyboard("text"); }}><Icon name="keyboard" /></button>}
        <button type="button" className="cc-beside-act" aria-label="Reload" title="Reload" disabled={doing !== null} onClick={() => void use("reload")}><Icon name="sync" /></button>
        <button type="button" className="cc-beside-act" aria-label="End page" title="End page" disabled={doing !== null} onClick={() => void use("close")}><Icon name="x" /></button>
        <button type="button" className={panel.user ? "dbtn pri" : "dbtn"} onClick={() => send({ kind: panel.user ? "hand_back" : "take_over" })}>{panel.user ? "Done" : "Take over"}</button>
      </div>
    </div>}
    {has && panel.dialog !== null && <div className="cc-browser-bar" role="alertdialog" aria-label="The page asks">
      <span>{panel.dialog || "The page asks you to confirm."}</span>
      <div>
        <button type="button" className="dbtn" onClick={() => send({ kind: "answer_dialog", accept: false })}>Cancel</button>
        <button type="button" className="dbtn pri" onClick={() => send({ kind: "answer_dialog", accept: true })}>OK</button>
      </div>
    </div>}
    <div ref={stage} className="cc-browser-stage">
      <canvas ref={canvas} hidden={!live} role="img" aria-label="The page in the assistant's browser" data-user={has ? "" : undefined} data-owns-touch={has ? "" : undefined}
        onPointerDown={press("pointer_down")} onPointerUp={press("pointer_up")} onPointerMove={move} onContextMenu={event => event.preventDefault()} />
      {/* Holds the keyboard, and Escape with it, while the user has the browser. */}
      {has && MOBILE && <input key={into} ref={keys} type={into} className="cc-browser-keys" aria-label="Type in the page" autoComplete={NOT_SAVED} autoCorrect="off" autoCapitalize="off" spellCheck={false}
        onFocus={() => setTyping(true)} onBlur={() => setTyping(false)}
        onInput={event => typeOnPhone(event.nativeEvent instanceof InputEvent && event.nativeEvent.isComposing)} onKeyDown={key} onPaste={paste} />}
      {has && !MOBILE && <textarea ref={keys} className="cc-browser-keys" aria-label="Type in the page" data-keeps-escape="" autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
        onInput={event => { if (!(event.nativeEvent instanceof InputEvent && event.nativeEvent.isComposing)) type(); }} onCompositionEnd={type} onKeyDown={key} onPaste={paste} />}
      {!live && <Waiting panel={panel} trouble={trouble} opening={doing === "reopen"} again={() => setAttempt(n => n + 1)} reopen={() => void use("reopen")} />}
    </div>
  </div>;
}

/// Clicks in a row at one place: pointer events do not count them.
let last = { at: 0, x: 0, y: 0, clicks: 0 };
function clicksOf(kind: "pointer_down" | "pointer_up", event: Pick<PointerEvent, "timeStamp" | "clientX" | "clientY">): number {
  if (kind === "pointer_down") {
    const near = event.timeStamp - last.at < 400 && Math.hypot(event.clientX - last.x, event.clientY - last.y) < 6;
    last = { at: event.timeStamp, x: event.clientX, y: event.clientY, clicks: near ? Math.min(last.clicks + 1, 3) : 1 };
  }
  return Math.max(last.clicks, 1);
}

function Waiting({ panel, trouble, opening, again, reopen }: { panel: BrowserPanel; trouble: string; opening: boolean; again(): void; reopen(): void }) {
  const { phase } = panel;
  switch (phase.kind) {
    case "live": return null;
    case "opening": return <div className="dmuted dcenter dfill cc-beside-note" role="status">Opening the browser</div>;
    case "closed": return <div className="dmuted dcenter dfill cc-beside-note" role="status">No page is open in this chat. Ask Thingy to open one, and it shows here.</div>;
    case "stuck": return <div className="dmuted dcenter dfill cc-beside-note" role="alert"><div>{trouble || "The page stopped responding, so it was closed."}<p><button type="button" className="dbtn" disabled={opening} onClick={reopen}>{opening ? "Opening" : "Reopen"}</button></p></div></div>;
    case "stopped": return <div className="dmuted dcenter dfill cc-beside-note" role="alert"><div>{phase.message}{phase.again && <p><button type="button" className="dbtn" onClick={again}>Try again</button></p>}</div></div>;
  }
}
