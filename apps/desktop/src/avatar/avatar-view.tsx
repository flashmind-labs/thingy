import { Fragment, useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { OrbAsks } from "../chat/approvals.ts";
import { AppLogo } from "../chat/applogo-view.tsx";
import { invoke, Channel, listen } from "../ui/tauri.ts";
import { ZOOMED } from "../ui/zoom-state.ts";
import { asked as askedCard, caption, face, readCorner, readView, readWork, replyDone, REPLY_SHOWN_MS, type Approval, type Corner, type Mood, type View } from "./avatar-state.ts";
import { panelLines, readPanelView, toastMs, type PanelView } from "./pill-state.ts";
import { Pill, type PillToast } from "./pill-view.tsx";

interface Waiting { session: string; approval: Approval; work: boolean }
interface Notice { id: number; title: string; snippet: string }
interface Loaded { tucked: boolean; bar: boolean; docked: boolean; corner: unknown; goal: string | null }
type LiveEvent = { kind: "view" } | { kind: "level"; level: number } | { kind: "toast"; text: string; bad: boolean } | { kind: "soon"; ms: number | null } | { kind: "sent"; text: string } | { kind: "left" } | ({ kind: "approval" } & Waiting) | { kind: "answered" | "withdrawn"; query_id: string };
type Decision = "allow" | "always" | "deny" | "session";
type NoticeAction = "dismiss" | "play" | "open";
/// Where a press on the robot went down, until it moves far enough to be a drag.
type Press = { x: number; y: number } | null;
const ignore = () => {};
const ringStyle = (ms: number): CSSProperties & { "--ms": string } => ({ "--ms": `${ms}ms` });
const clip = (s: string, n: number) => s.length > n ? `${s.slice(0, n - 1).trimEnd()}…` : s;
/// How far a press moves, in CSS pixels, before it drags the robot instead of clicking it.
const DRAG_FROM = 4;

export function Avatar() {
  const [view, setView] = useState<View | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [toast, setToast] = useState<PillToast | null>(null);
  const [failure, setFailure] = useState("");
  const [goal, setGoal] = useState<string | null>(null);
  const [tucked, setTucked] = useState(false);
  const [bar, setBar] = useState(false);
  /// Docked at the top of the screen as live mode's pill.
  const [docked, setDocked] = useState(false);
  /// Live mode's view as the pill reads it, and the last message it sent.
  const [pillView, setPillView] = useState<PanelView | null>(null);
  const [sent, setSent] = useState("");
  const [corner, setCorner] = useState<Corner>({ side: "right", edge: "bottom" });
  const [life, resetLife] = useReducer((n: number) => n + 1, 0);
  const [, redrawAsks] = useReducer((n: number) => n + 1, 0);
  const asks = useRef(new OrbAsks<Waiting>());
  const currentNotice = useRef<Notice | null>(null);
  const live = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const robot = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const press = useRef<Press>(null);
  /// The countdown before a pause sends; a new key starts its animation over.
  const [ring, setRing] = useState<{ ms: number; key: number } | null>(null);
  const waiting = asks.current.shown;
  const shown = face({ view: live.current ? view : null, goal, tucked, bar, docked, asking: !!waiting || !!notice });
  const noteText = toast?.text ?? (live.current && view?.finishing ? "Sending…" : live.current && view?.phase === "holding" ? "Let go to send" : "");
  /// The finished reply hidden by its timer or a click.
  const [dismissed, setDismissed] = useState<string | null>(null);
  // The chip already says the step.
  const said = live.current && view && shown.say ? caption(view) : null;
  const line = said?.kind === "step" || (said?.kind === "reply" && said.text === dismissed) ? null : said;
  const finished = line?.kind === "reply" && !!view && replyDone(view) ? line.text : null;

  const fit = useCallback(() => {
    const box = root.current?.getBoundingClientRect();
    if (!box) return;
    void invoke<unknown>("fit_avatar", { width: Math.ceil(box.width), height: Math.ceil(box.height), tab: shown.shape === "tab" })
      .then(next => setCorner(was => { const read = readCorner(next); return read.side === was.side && read.edge === was.edge ? was : read; }))
      .catch(ignore);
  }, [shown.shape]);
  const soon = useCallback((ms: number | null) => {
    setRing(was => ms === null ? null : { ms: Math.max(1, ms), key: (was?.key ?? 0) + 1 });
  }, []);
  const ask = useCallback((w: Waiting) => {
    if (!asks.current.add(w)) return;
    if (asks.current.count === 1) setFailure("");
    redrawAsks();
  }, []);
  const answer = async (decision: Decision) => {
    const asked = asks.current.answer();
    if (!asked) return;
    setFailure(""); redrawAsks();
    const queryId = asked.approval.query_id;
    try {
      if (asked.work) await invoke("answer_work", { session: asked.session, queryId, decision });
      else await invoke("answer_approval", { session: asked.session, queryId, decision, onEvent: new Channel() });
    } catch (error) { asks.current.failed(asked); setFailure(String(error)); redrawAsks(); }
  };
  const noticeAction = (action: NoticeAction) => {
    const old = currentNotice.current;
    if (!old) return;
    currentNotice.current = null; setNotice(null);
    void invoke(`${action}_notice`, { id: old.id }).catch(ignore);
  };

  // The window is as big as what shows, so the desktop around it keeps its clicks.
  useLayoutEffect(() => {
    const box = root.current;
    if (!box) return;
    const watch = new ResizeObserver(fit);
    watch.observe(box);
    fit();
    window.addEventListener(ZOOMED, fit);
    return () => { watch.disconnect(); window.removeEventListener(ZOOMED, fit); };
  }, [fit]);

  useEffect(() => {
    let closed = false;
    const stops: (() => void)[] = [];
    const register = (promise: Promise<() => void>) => { void promise.then(stop => { if (closed) stop(); else stops.push(stop); }).catch(ignore); };
    register(listen<Notice | null>("notice-card", ({ payload }) => { currentNotice.current = payload; setNotice(payload); }));
    register(listen<unknown>("avatar-corner", ({ payload }) => setCorner(readCorner(payload))));
    register(listen<boolean>("avatar-tucked", ({ payload }) => setTucked(payload === true)));
    register(listen<boolean>("avatar-bar", ({ payload }) => setBar(payload === true)));
    register(listen<boolean>("avatar-docked", ({ payload }) => setDocked(payload === true)));
    register(listen<unknown>("desktop-work", ({ payload }) => setGoal(was => readWork(payload, was))));
    register(listen<LiveEvent>("live", ({ payload: event }) => {
      if (event.kind === "view") {
        const next = readView(event);
        if (!next) return;
        live.current = true; setView(next); setPillView(readPanelView(event)); if (next.phase !== "listening") soon(null);
      }
      else if (event.kind === "level") robot.current?.style.setProperty("--lvl", Math.min(1, event.level).toFixed(3));
      else if (event.kind === "approval") ask({ session: event.session, approval: event.approval, work: event.work });
      else if (event.kind === "answered" || event.kind === "withdrawn") {
        const first = asks.current.shown?.approval.query_id === event.query_id;
        if (asks.current.remove(event.query_id)) { if (first) setFailure(""); redrawAsks(); }
      } else if (event.kind === "toast") {
        const bad = event.bad === true;
        setToast({ text: event.text, bad }); if (timer.current !== null) clearTimeout(timer.current);
        timer.current = setTimeout(() => setToast(null), toastMs(bad));
      } else if (event.kind === "soon") soon(event.ms);
      else if (event.kind === "sent") { soon(null); setSent(typeof event.text === "string" ? event.text : ""); }
      else if (event.kind === "left") {
        asks.current.clear(); redrawAsks(); setFailure(""); live.current = false; setView(null); setPillView(null); setSent("");
        if (timer.current !== null) clearTimeout(timer.current);
        setToast(null); soon(null);
      }
    }));
    void invoke<Loaded | null>("avatar_state").then(state => {
      if (closed || !state) return;
      setTucked(state.tucked); setBar(state.bar); setDocked(state.docked === true); setCorner(readCorner(state.corner)); setGoal(state.goal);
    }).catch(ignore);
    void invoke<Waiting[]>("live_approval").then(items => { if (!closed) for (const item of items ?? []) ask(item); }).catch(ignore);
    void invoke<Notice | null>("notice_card").then(item => { if (!closed && item && !currentNotice.current) { currentNotice.current = item; setNotice(item); } }).catch(ignore);
    return () => { closed = true; stops.forEach(stop => stop()); if (timer.current !== null) clearTimeout(timer.current); };
  }, [ask, soon]);

  // A finished reply hides after a while; one still being written stays.
  useEffect(() => {
    if (finished === null) return;
    const hide = setTimeout(() => setDismissed(finished), REPLY_SHOWN_MS);
    return () => clearTimeout(hide);
  }, [finished]);

  // A press that stays put is a click and talks; one that moves drags the window, natively, so it follows the
  // pointer smoothly. Rust keeps where it is let go.
  // The press opens the microphone, so the live mode its click starts hears from the first word.
  const down = (e: ReactPointerEvent) => {
    if (e.button !== 0) return;
    press.current = { x: e.screenX, y: e.screenY };
    if (!live.current) void invoke("avatar_warm").catch(ignore);
  };
  const move = (e: ReactPointerEvent) => {
    const from = press.current;
    // Docked at the top of the screen it stays put.
    if (docked) return;
    if (!from || !(e.buttons & 1) || Math.hypot(e.screenX - from.x, e.screenY - from.y) < DRAG_FROM) return;
    press.current = null;
    void invoke("plugin:window|start_dragging", { label: "avatar" }).catch(ignore);
  };
  const up = () => {
    if (!press.current) return;
    press.current = null;
    void invoke("avatar_talk").catch(ignore);
  };

  if (shown.shape === "tab") {
    return <div ref={root} className={`av tabbed ${corner.side}`}>
      <button className="atab" id="tab" aria-label="Show Thingy" onClick={() => void invoke("avatar_tuck", { tucked: false }).catch(ignore)} onContextMenu={e => { e.preventDefault(); void invoke("avatar_menu").catch(ignore); }}><i /></button>
    </div>;
  }

  const behind = asks.current.count - 1;
  const grant = /for a routine$/.test(waiting?.approval.action ?? "");
  const shownAsk = waiting ? askedCard(waiting.approval) : null;
  const fields = shownAsk?.fields.slice(0, 3) ?? [];
  const more = (shownAsk?.fields.length ?? 0) - fields.length;
  const replying = !view?.title && (view?.phase === "thinking" || view?.phase === "speaking");
  const pill = docked && live.current && pillView ? panelLines(pillView, sent) : null;
  const cell = <div className={`acell${live.current && view?.phase === "holding" ? " hold" : ""}`} id="robot" ref={robot} data-mood={shown.mood} role="button" aria-label={live.current ? "Talk to Thingy, or stop it" : "Talk to Thingy"}
    onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={() => { press.current = null; }}
    onContextMenu={e => { e.preventDefault(); press.current = null; void invoke("avatar_menu").catch(ignore); }}>
    <Robot mood={shown.mood} />
    {ring && <span key={ring.key} className="asoon" id="ring" aria-hidden="true" style={ringStyle(ring.ms)} />}
    {live.current && !pill && <button className="ox" id="x" aria-label={view?.title ? "Stop the voice note" : replying ? "Cancel the reply" : "Leave live mode"} onPointerDown={e => e.stopPropagation()} onPointerUp={e => e.stopPropagation()} onClick={e => { e.stopPropagation(); void invoke("cancel_live").catch(ignore); }}><CloseIcon/></button>}
  </div>;
  return <div ref={root} className={pill ? "av docked" : `av ${corner.side} ${corner.edge}`}>
    {pill && <Pill lines={pill} toast={toast} robot={cell} />}
    {shown.cards && <div className="astack">
      <div className={`otoast${toast?.bad ? " bad" : ""}`} id="toast" role="status" hidden={!noteText || !shown.say}>{noteText}</div>
      <div className={`osay ${line?.kind ?? ""}`} id="say" role="status" aria-live="polite" hidden={!line} onClick={() => { if (line?.kind === "reply") setDismissed(line.text); }}>
        {line && <span className="otext">{line.text}</span>}
      </div>
      <div className="dcard oask" id="ask" role="button" aria-label="Open the chat to see the whole request" hidden={!waiting} onClick={() => { const item = asks.current.shown; if (item) void invoke("open_approval", { session: item.session }).catch(ignore); }}>
        {waiting && <><div className="head"><AppLogo key={waiting.approval.query_id} app={waiting.approval.app} onReady={fit} /><div className="tt"><b title={shownAsk?.title}>{shownAsk?.title}</b><small>{waiting.work ? "Background work asks first" : `${waiting.approval.app} asks first`}</small></div></div>
        {fields.length > 0 && <div className="kv">{fields.map((f, i) => <Fragment key={i}><span>{clip(f.label, 24)}</span><span title={f.value}>{clip(f.value.replace(/\s+/g, " "), 120)}</span></Fragment>)}</div>}
        {more > 0 && <div className="more">{more} more in the chat</div>}{behind > 0 && <div className="more">{behind} more waiting after this</div>}{failure && <div className="err">{failure}</div>}
        <div className="acts">{([["allow", "Allow", "dbtn pri"], ...(!grant ? [["always", "Always", "dbtn"]] as const : []), ["deny", "Deny", "dbtn warn"], ...(!grant ? [["session", "Allow for this session", "dbtn wide"]] as const : [])] as const).map(([decision, label, cls]) => <button key={decision} className={cls} onClick={e => { e.stopPropagation(); void answer(decision); }}>{label}</button>)}</div></>}
      </div>
      <div className="dcard onote" id="notice" role="button" aria-label="Open the chat" hidden={!notice} onClick={() => noticeAction("open")} onMouseEnter={() => { if (currentNotice.current) void invoke("hold_notice", { id: currentNotice.current.id, held: true }).catch(ignore); }} onMouseLeave={() => { if (currentNotice.current) { void invoke("hold_notice", { id: currentNotice.current.id, held: false }).catch(ignore); resetLife(); } }}>
        {notice && <><div className="head"><div className="tt"><b title={notice.title}>{notice.title}</b><small>New message</small></div><button className="nx" aria-label="Dismiss" onClick={e => { e.stopPropagation(); noticeAction("dismiss"); }}><CloseIcon/></button></div>{notice.snippet && <div className="snip">{notice.snippet}</div>}<div className="acts"><button className="dbtn pri" onClick={e => { e.stopPropagation(); noticeAction("play"); }}><svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>Play</button><button className="dbtn" onClick={e => { e.stopPropagation(); noticeAction("open"); }}>Open<kbd>⌥ ⌥</kbd></button></div><div className="life"><i key={life}/></div></>}
      </div>
    </div>}
    {!pill && <div className="arow">
      {shown.chip && <div className="achip" id="chip" role="status"><i />{shown.chip}</div>}
      {cell}
    </div>}
  </div>;
}

/// Thingy as the app icon draws it: a coral pager with a green pixel screen for a face, on a 64 grid.
export function Robot({ mood }: { mood: Mood }) {
  const body = useRef<SVGSVGElement>(null);
  const eyes = useRef<SVGGElement>(null);
  useIdleLife(mood, body, eyes);
  return <svg ref={body} className={`bot ${mood}`} width="56" height="56" viewBox="0 0 64 64" aria-hidden="true">
    {mood === "listening" && <><circle className="ping" cx="35" cy="6" r="4" /><circle className="ping late" cx="35" cy="6" r="4" /></>}
    <g className="antenna">
      <rect x="31" y="6" width="3" height="10" rx="1.5" fill="var(--bot-dark)" transform="rotate(14 32 16)" />
      <circle cx="35" cy="6" r="4" fill="var(--bot)" />
    </g>
    <rect x="25" y="13" width="14" height="6" rx="3" fill="var(--bot-dark)" />
    <rect x="4" y="29" width="7" height="15" rx="3" fill="var(--bot-dark)" />
    <rect x="53" y="29" width="7" height="15" rx="3" fill="var(--bot-dark)" />
    <rect x="8" y="16" width="48" height="42" rx="14" fill="var(--bot)" />
    <rect x="8" y="16" width="48" height="10" rx="5" fill="var(--bot-light)" opacity=".35" />
    <rect x="15" y="22" width="34" height="28" rx="7" fill="var(--bot-screen)" />
    <rect x="17" y="24" width="30" height="5" rx="2.5" fill="#fff" opacity=".12" />
    <Screen mood={mood} eyes={eyes} />
  </svg>;
}

/// How often the robot blinks at rest; every third blink it bobs too.
const BLINK_EVERY = 4200;
const BLINK: Keyframe[] = [{ transform: "scaleY(1)" }, { transform: "scaleY(0.1)" }, { transform: "scaleY(1)" }];
const BOB: Keyframe[] = [{ transform: "translateY(0)" }, { transform: "translateY(-3px)" }, { transform: "translateY(0)" }];
const EASE = "cubic-bezier(0.22, 1, 0.36, 1)";

/// At rest the robot blinks and now and then bobs, each a short one-off animation from a slow timer: the window is
/// up all day, and a loop that never ends keeps the page drawing.
function useIdleLife(mood: Mood, body: RefObject<SVGSVGElement | null>, eyes: RefObject<SVGGElement | null>) {
  useEffect(() => {
    if (mood !== "idle" || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    let beat = 0;
    const tick = setInterval(() => {
      if (document.hidden) return;
      eyes.current?.animate(BLINK, { duration: 220, easing: EASE });
      if (++beat % 3 === 0) body.current?.animate(BOB, { duration: 3200, easing: EASE });
    }, BLINK_EVERY);
    return () => clearInterval(tick);
  }, [mood, body, eyes]);
}

/// The pixels on the robot's screen for `mood`.
function Screen({ mood, eyes }: { mood: Mood; eyes: RefObject<SVGGElement | null> }) {
  switch (mood) {
    case "idle": return <>
      <g className="eyes" ref={eyes}><rect x="22" y="29" width="4" height="6" /><rect x="38" y="29" width="4" height="6" /></g>
      <g><rect x="26" y="39" width="2" height="2" /><rect x="28" y="41" width="8" height="2" /><rect x="36" y="39" width="2" height="2" /></g>
    </>;
    case "listening":
    case "speaking": return <>
      <g className="blink"><rect x="22" y="27" width="4" height="5" /><rect x="38" y="27" width="4" height="5" /></g>
      <g className="meter">{[23, 27, 31, 35, 39].map(x => <rect key={x} className="lv" x={x} y="35" width="2.4" height="10" rx="1" />)}</g>
    </>;
    case "working": return <>
      <g className="look"><rect x="22" y="28" width="4" height="4" /><rect x="38" y="28" width="4" height="4" /></g>
      <g>{[26, 31, 36].map(x => <rect key={x} className="dot" x={x} y="39" width="3" height="3" />)}</g>
    </>;
  }
}

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>; }
