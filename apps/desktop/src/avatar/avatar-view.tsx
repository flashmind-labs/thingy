import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { onlyOnce, OrbAsks, showsAll } from "../chat/approvals.ts";
import { AppLogo } from "../chat/applogo-view.tsx";
import { invoke, Channel, listen } from "../ui/tauri.ts";
import { ZOOMED } from "../ui/zoom-state.ts";
import { FRONT, type Place } from "../overlay/overlay-state.ts";
import { asked as askedCard, caption, face, readCorner, readWork, readWorkPlace, replyDone, REPLY_SHOWN_MS, type Approval, type Corner } from "./avatar-state.ts";
import { earconForToast, earconForView, mayPlay, play, prime, type Earcon } from "./earcons.ts";
import { island, openUiBlocks, panelLines, readPanelView, replyShownMs, toastMs, type PanelView, type PillToast, type Row } from "./pill-state.ts";
import { Capsule, type Notch } from "./pill-view.tsx";
import { animateThrow, type ThrowAnimation } from "./throw-animation.ts";
import { Robot } from "../ui/avatar.tsx";

interface Waiting { session: string; approval: Approval; work: boolean }
interface Notice { id: number; title: string; snippet: string }
/// What the page needs when it loads; `live` is live mode's view, which a page made after live mode started missed.
interface Loaded { native: boolean; tucked: boolean; bar: boolean; docked: boolean; notch: unknown; corner: unknown; goal: string | null; live: unknown }
type LiveEvent = { kind: "view" } | { kind: "level"; level: number } | { kind: "toast"; text: string; bad: boolean } | { kind: "soon"; ms: number | null } | { kind: "sent"; text: string } | { kind: "left" } | ({ kind: "approval" } & Waiting) | { kind: "answered" | "withdrawn"; query_id: string };
type Decision = "allow" | "always" | "deny" | "session";
type NoticeAction = "dismiss" | "play" | "open";
/// Where a press on the robot went down, until it moves far enough to be a drag; `talk` unless it caught the robot
/// in flight, which only stops it.
type Press = { x: number; y: number; talk: boolean } | null;
const ignore = () => {};
const ringStyle = (ms: number): CSSProperties & { "--ms": string } => ({ "--ms": `${ms}ms` });
const clip = (s: string, n: number) => s.length > n ? `${s.slice(0, n - 1).trimEnd()}…` : s;
/// How far a press moves, in CSS pixels, before it drags the robot instead of clicking it.
const DRAG_FROM = 4;

/// `payload` as the notch's size, or null for a screen with none.
function readNotch(payload: unknown): Notch | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  const { width, height } = record;
  return typeof width === "number" && typeof height === "number" && width > 0 && height > 0 ? { width, height } : null;
}


export function Avatar() {
  const [view, setView] = useState<PanelView | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [toast, setToast] = useState<PillToast | null>(null);
  const [failure, setFailure] = useState("");
  const [goal, setGoal] = useState<string | null>(null);
  const [place, setPlace] = useState<Place>(FRONT);
  const [tucked, setTucked] = useState(false);
  const [bar, setBar] = useState(false);
  /// Docked at the top of the screen as live mode's pill.
  const [docked, setDocked] = useState(false);
  /// The notch of the screen it is docked on.
  const [notch, setNotch] = useState<Notch | null>(null);
  /// The last message live mode sent.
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
  const nativeDrag = useRef(false);
  const press = useRef<Press>(null);
  const flight = useRef<ThrowAnimation | null>(null);
  /// The native side hearing of the last press, which its release waits for.
  const pressed = useRef<Promise<unknown>>(Promise.resolve());
  /// The countdown before a pause sends; a new key starts its animation over.
  const [ring, setRing] = useState<{ ms: number; key: number } | null>(null);
  const waiting = asks.current.shown;
  const shown = face({ view: live.current ? view : null, goal, place, tucked, bar, docked, asking: !!waiting || !!notice });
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
  const onThrown = useCallback((payload: unknown) => {
    if (!robot.current) return;

    flight.current?.cancel();
    flight.current = animateThrow(payload, robot.current, () => { flight.current = null; });
  }, []);
  const soon = useCallback((ms: number | null) => {
    setRing(was => ms === null ? null : { ms: Math.max(1, ms), key: (was?.key ?? 0) + 1 });
  }, []);
  /// Live mode's view as the page last read it, for the sounds its changes make.
  const heard = useRef<PanelView | null>(null);
  /// Plays `earcon` unless the user is talking or sounds are off.
  const chime = useCallback((earcon: Earcon | null) => {
    if (earcon && mayPlay(heard.current)) play(earcon);
  }, []);
  /// Live mode's view `event`; `loaded` when the page just loaded into a live mode already going, which plays nothing.
  const onView = useCallback((event: unknown, loaded = false) => {
    const next = readPanelView(event);
    if (!next) return;
    const was = heard.current;
    heard.current = next;
    if (!loaded) chime(earconForView(was, next));
    live.current = true; setView(next); if (next.phase !== "listening") soon(null);
  }, [soon, chime]);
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
    register(listen<boolean>("avatar-docked", ({ payload }) => {
      if (payload === true) flight.current?.cancel();
      setDocked(payload === true);
    }));
    register(listen<unknown>("avatar-thrown", ({ payload }) => onThrown(payload)));
    register(listen<unknown>("avatar-notch", ({ payload }) => setNotch(readNotch(payload))));
    register(listen<unknown>("desktop-work", ({ payload }) => {
      setGoal(was => readWork(payload, was));
      setPlace(was => readWorkPlace(payload, was));
    }));
    register(listen<LiveEvent>("live", ({ payload: event }) => {
      if (event.kind === "view") onView(event);
      else if (event.kind === "level") {
        const level = Math.min(1, event.level).toFixed(3);
        robot.current?.style.setProperty("--lvl", level);
        root.current?.style.setProperty("--lvl", level);
      }
      else if (event.kind === "approval") ask({ session: event.session, approval: event.approval, work: event.work });
      else if (event.kind === "answered" || event.kind === "withdrawn") {
        const first = asks.current.shown?.approval.query_id === event.query_id;
        if (asks.current.remove(event.query_id)) { if (first) setFailure(""); redrawAsks(); }
      } else if (event.kind === "toast") {
        const bad = event.bad === true;
        chime(earconForToast(event.text, bad));
        setToast({ text: event.text, bad }); if (timer.current !== null) clearTimeout(timer.current);
        timer.current = setTimeout(() => setToast(null), toastMs(bad));
      } else if (event.kind === "soon") soon(event.ms);
      else if (event.kind === "sent") { soon(null); chime("got"); setSent(typeof event.text === "string" ? event.text : ""); }
      else if (event.kind === "left") {
        chime("off"); heard.current = null;
        asks.current.clear(); redrawAsks(); setFailure(""); live.current = false; setView(null); setSent("");
        if (timer.current !== null) clearTimeout(timer.current);
        setToast(null); soon(null);
      }
    }));
    void invoke<Loaded | null>("avatar_state").then(state => {
      if (closed || !state) return;
      nativeDrag.current = state.native === true;
      setTucked(state.tucked); setBar(state.bar); setDocked(state.docked === true); setNotch(readNotch(state.notch)); setCorner(readCorner(state.corner)); setGoal(state.goal);
      if (!live.current) onView(state.live, true);
    }).catch(ignore);
    void invoke<Waiting[]>("live_approval").then(items => { if (!closed) for (const item of items ?? []) ask(item); }).catch(ignore);
    void invoke<Notice | null>("notice_card").then(item => { if (!closed && item && !currentNotice.current) { currentNotice.current = item; setNotice(item); } }).catch(ignore);
    return () => {
      closed = true; stops.forEach(stop => stop()); if (timer.current !== null) clearTimeout(timer.current);
      flight.current?.cancel();
    };
  }, [ask, soon, onView, onThrown, chime]);

  // A finished reply hides after a while; one still being written stays.
  useEffect(() => {
    if (finished === null) return;
    const hide = setTimeout(() => setDismissed(finished), REPLY_SHOWN_MS);
    return () => clearTimeout(hide);
  }, [finished]);

  // The capsule: a finished reply goes after a while unless the pointer is on it, and a click dismisses it.
  const [gone, setGone] = useState<string | null>(null);
  const [held, setHeld] = useState(false);
  const cards = useCardRows(view?.reply ?? "", view?.held ?? false);
  const full = view && cards.length ? { ...view, rows: [...view.rows, ...cards] } : view;
  const lines = shown.pill && live.current && full ? panelLines(full, sent) : null;
  const top = lines && full ? island(lines, full, toast, goal, gone, place) : null;
  const reply = top?.reply ?? null;
  const settled = top?.lead.kind === "reply" && !top.lead.streaming;
  const shownFor = replyShownMs(top?.rows.length ?? 0);
  useEffect(() => {
    if (!settled || held || reply === null) return;
    const hide = setTimeout(() => setGone(reply), shownFor);
    return () => clearTimeout(hide);
  }, [settled, held, reply, shownFor]);


  // A press that stays put is a click; one that moves drags the window, natively, so it follows the pointer
  // smoothly. Rust keeps where it is let go, or throws it on when it is let go moving (`onThrown`). Rust also counts
  // the clicks: one opens the bar with the robot beside it, a double click starts live mode, and the press of that
  // second click opens the microphone, so live mode hears from the first word.
  const down = (e: ReactPointerEvent) => {
    if (e.button !== 0) return;
    prime();
    // A press catches a robot in flight.
    const talk = !flight.current;
    flight.current?.catch();
    press.current = { x: e.screenX, y: e.screenY, talk };
    // The native side tells a click from a drag, a throw or a catch when it is let go.
    pressed.current = invoke("avatar_warm", { warm: talk && !live.current }).catch(ignore);
  };
  const move = (e: ReactPointerEvent) => {
    const from = press.current;
    // Docked at the top of the screen it stays put.
    if (docked) return;
    if (!from || !(e.buttons & 1) || Math.hypot(e.screenX - from.x, e.screenY - from.y) < DRAG_FROM) return;
    press.current = null;
    if (!nativeDrag.current) void invoke("plugin:window|start_dragging", { label: "avatar" }).catch(ignore);
  };
  const up = (e: ReactPointerEvent) => {
    if (!press.current) return;
    const { talk, x, y } = press.current;
    press.current = null;
    if (talk && Math.hypot(e.screenX - x, e.screenY - y) < DRAG_FROM) void pressed.current.then(() => invoke("avatar_talk")).catch(ignore);
  };

  if (shown.shape === "tab") {
    return <div ref={root} className={`av tabbed ${corner.side}`}>
      <button className="atab" id="tab" aria-label="Show Thingy" onClick={() => void invoke("avatar_tuck", { tucked: false }).catch(ignore)} onContextMenu={e => { e.preventDefault(); void invoke("avatar_menu").catch(ignore); }}><i /></button>
    </div>;
  }

  const openAsk = () => { const item = asks.current.shown; if (item) void invoke("open_approval", { session: item.session }).catch(ignore); };
  const behind = asks.current.count - 1;
  const grant = onlyOnce(waiting?.approval.action);
  const shownAsk = waiting ? askedCard(waiting.approval) : null;
  const fields = shownAsk?.fields.slice(0, 3) ?? [];
  const more = (shownAsk?.fields.length ?? 0) - fields.length;
  const replying = !view?.title && (view?.phase === "thinking" || view?.phase === "speaking");
  const pill = lines && view && top ? { mode: lines.mode, island: top, holdOnly: view.hold_only } : null;
  const cell = <div className={`acell${live.current && view?.phase === "holding" ? " hold" : ""}`} id="robot" ref={robot} data-mood={shown.mood} role="button" aria-label={live.current ? "Talk to Thingy, or stop it" : "Ask Thingy, or double click to talk"}
    onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={() => { press.current = null; }}
    onContextMenu={e => { e.preventDefault(); press.current = null; void invoke("avatar_menu").catch(ignore); }}>
    <Robot mood={shown.mood} />
    {ring && <span key={ring.key} className="asoon" id="ring" aria-hidden="true" style={ringStyle(ring.ms)} />}
    {live.current && !pill && <button className="ox" id="x" aria-label={view?.title ? "Stop the voice note" : replying ? "Cancel the reply" : "Leave live mode"} onPointerDown={e => e.stopPropagation()} onPointerUp={e => e.stopPropagation()} onClick={e => { e.stopPropagation(); void invoke("cancel_live").catch(ignore); }}><CloseIcon/></button>}
  </div>;
  return <div ref={root} className={pill ? "av docked" : `av ${corner.side} ${corner.edge}`}>
    {pill && <Capsule mode={pill.mode} island={pill.island} notch={notch} robot={cell} holdOnly={pill.holdOnly}
      onDismiss={() => { if (reply) setGone(reply); }} onHold={setHeld} />}
    {shown.cards && <div className="astack">
      <div className={`otoast${toast?.bad ? " bad" : ""}`} id="toast" role="status" hidden={!noteText || !shown.say}>{noteText}</div>
      <div className={`osay ${line?.kind ?? ""}`} id="say" role="status" aria-live="polite" hidden={!line} onClick={() => { if (line?.kind === "reply") setDismissed(line.text); }}>
        {line && <span className="otext">{line.text}</span>}
      </div>
      <div className="dcard oask" id="ask" role="button" aria-label="Open the chat to see the whole request" hidden={!waiting} onClick={openAsk}>
        {waiting && <><div className="head"><AppLogo key={waiting.approval.query_id} app={waiting.approval.app} onReady={fit} /><div className="tt"><b title={shownAsk?.title}>{shownAsk?.title}</b><small>{waiting.work ? "Background work asks first" : `${waiting.approval.app} asks first`}</small></div></div>
        {fields.length > 0 && <div className="kv">{fields.map((f, i) => <Fragment key={i}><span>{clip(f.label, 24)}</span><span title={f.value}>{clip(f.value.replace(/\s+/g, " "), 120)}</span></Fragment>)}</div>}
        {more > 0 && <div className="more">{more} more in the chat</div>}{behind > 0 && <div className="more">{behind} more waiting after this</div>}{failure && <div className="err">{failure}</div>}
        {showsAll(waiting.approval.action)
          // This card cuts the text, which can be another person's: only the chat, which shows all of it, allows it.
          ? <div className="acts"><button className="dbtn pri" onClick={e => { e.stopPropagation(); openAsk(); }}>Open the chat</button><button className="dbtn warn" onClick={e => { e.stopPropagation(); void answer("deny"); }}>Deny</button></div>
          : <div className="acts">{([["allow", "Allow", "dbtn pri"], ...(!grant ? [["always", "Always", "dbtn"]] as const : []), ["deny", "Deny", "dbtn warn"], ...(!grant ? [["session", "Allow in this chat", "dbtn wide"]] as const : [])] as const).map(([decision, label, cls]) => <button key={decision} className={cls} onClick={e => { e.stopPropagation(); void answer(decision); }}>{label}</button>)}</div>}</>}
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

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>; }

const NO_ROWS: Row[] = [];

/// The cards the reply draws in the chat, as rows. The parser loads with the first block. Those of a
/// `held` reply are words alone: in the chat, a press that names the address loads or opens the rest.
function useCardRows(reply: string, held: boolean): Row[] {
  const blocks = openUiBlocks(reply), key = blocks.join("\n");
  const [read, setRead] = useState<{ key: string; rows: Row[] }>({ key: "", rows: NO_ROWS });

  useEffect(() => {
    if (!key) return;
    let gone = false;
    import("./pill-cards.ts").then(
      ({ cardRows }) => { if (!gone) setRead({ key, rows: cardRows(blocks) }); },
      (error: unknown) => console.warn("reading a reply's cards:", error),
    );
    return () => { gone = true; };
  }, [key]);

  const rows = key && read.key === key ? read.rows : NO_ROWS;
  // The capsule knows the row that is open by its object.
  return useMemo(() => held ? rows.map(row => ({ ...row, url: null, image: null })) : rows, [held, rows]);
}
