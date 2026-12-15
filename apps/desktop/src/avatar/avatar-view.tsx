import { Fragment, useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { OrbAsks } from "../chat/approvals.ts";
import { AppLogo } from "../chat/applogo-view.tsx";
import { invoke, Channel, listen } from "../ui/tauri.ts";
import { ZOOMED } from "../ui/zoom-state.ts";
import { asked as askedCard, caption, face, readCorner, readView, readWork, replyDone, REPLY_SHOWN_MS, type Approval, type Corner, type View } from "./avatar-state.ts";
import { cardShownMs, hears, island, panelLines, readPanelView, toastMs, type CardBody, type PanelView, type PillToast } from "./pill-state.ts";
import { Capsule, LiveCard, type Notch } from "./pill-view.tsx";
import { animateThrow, type ThrowAnimation } from "./throw-animation.ts";
import { Robot } from "../ui/avatar.tsx";

interface Waiting { session: string; approval: Approval; work: boolean }
interface Notice { id: number; title: string; snippet: string }
/// What the page needs when it loads; `live` is live mode's view, which a page made after live mode started missed.
interface Loaded { tucked: boolean; bar: boolean; docked: boolean; notch: unknown; corner: unknown; goal: string | null; live: unknown }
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
/// How long the card takes to fade and slide away.
const CARD_OUT_MS = 220;

/// `payload` as the notch's size, or null for a screen with none.
function readNotch(payload: unknown): Notch | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  const { width, height } = record;
  return typeof width === "number" && typeof height === "number" && width > 0 && height > 0 ? { width, height } : null;
}

/// What the card shows, as one string, so a new reply or new rows bring a dismissed card back.
function cardKey(body: CardBody): string {
  switch (body.kind) {
    // A turn's first words name it, so a card dismissed while the user talked comes back for the next turn.
    case "hearing": return `hearing:${(body.words || body.partial).slice(0, 24)}`;
    case "said": return `said:${body.text}`;
    case "reply": return `reply:${body.text}:${body.rows.length}`;
  }
}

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
  /// The notch of the screen it is docked on.
  const [notch, setNotch] = useState<Notch | null>(null);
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
  const flight = useRef<ThrowAnimation | null>(null);
  /// The native side hearing of the last press, which its release waits for.
  const pressed = useRef<Promise<unknown>>(Promise.resolve());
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
  const onThrown = useCallback((payload: unknown) => {
    if (!robot.current) return;

    flight.current?.cancel();
    flight.current = animateThrow(payload, robot.current, () => { flight.current = null; });
  }, []);
  const soon = useCallback((ms: number | null) => {
    setRing(was => ms === null ? null : { ms: Math.max(1, ms), key: (was?.key ?? 0) + 1 });
  }, []);
  const onView = useCallback((event: unknown) => {
    const next = readView(event);
    if (!next) return;
    live.current = true; setView(next); setPillView(readPanelView(event)); if (next.phase !== "listening") soon(null);
  }, [soon]);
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
    register(listen<unknown>("desktop-work", ({ payload }) => setGoal(was => readWork(payload, was))));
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
      setTucked(state.tucked); setBar(state.bar); setDocked(state.docked === true); setNotch(readNotch(state.notch)); setCorner(readCorner(state.corner)); setGoal(state.goal);
      if (!live.current) onView(state.live);
    }).catch(ignore);
    void invoke<Waiting[]>("live_approval").then(items => { if (!closed) for (const item of items ?? []) ask(item); }).catch(ignore);
    void invoke<Notice | null>("notice_card").then(item => { if (!closed && item && !currentNotice.current) { currentNotice.current = item; setNotice(item); } }).catch(ignore);
    return () => {
      closed = true; stops.forEach(stop => stop()); if (timer.current !== null) clearTimeout(timer.current);
      flight.current?.cancel();
    };
  }, [ask, soon, onView, onThrown]);

  // A finished reply hides after a while; one still being written stays.
  useEffect(() => {
    if (finished === null) return;
    const hide = setTimeout(() => setDismissed(finished), REPLY_SHOWN_MS);
    return () => clearTimeout(hide);
  }, [finished]);

  // The card under the capsule: a finished reply goes after a while unless the pointer is on it, and a click
  // dismisses it. It fades and slides away before it goes.
  const lines = shown.pill && live.current && pillView ? panelLines(pillView, sent) : null;
  const top = lines && pillView ? island(lines, pillView, toast, goal) : null;
  const body = top?.card ?? null;
  const key = body ? cardKey(body) : null;
  const [gone, setGone] = useState<string | null>(null);
  const [held, setHeld] = useState(false);
  const settled = body?.kind === "reply" && !body.streaming;
  const shownFor = body ? cardShownMs(body) : 0;
  useEffect(() => {
    if (!settled || held || key === null || key === gone) return;
    const hide = setTimeout(() => setGone(key), shownFor);
    return () => clearTimeout(hide);
  }, [settled, held, key, gone, shownFor]);
  const cardShown = body && key !== gone ? body : null;
  const shownKey = cardShown ? key : null;
  /// The last card shown, kept while it fades out.
  const lastCard = useRef<CardBody | null>(null);
  if (cardShown) lastCard.current = cardShown;
  const [leaving, setLeaving] = useState<CardBody | null>(null);
  useEffect(() => {
    if (shownKey !== null) { setLeaving(null); return; }
    const was = lastCard.current;
    if (!was) return;
    lastCard.current = null;
    setLeaving(was);
    const out = setTimeout(() => setLeaving(null), CARD_OUT_MS);
    return () => clearTimeout(out);
  }, [shownKey]);
  const cardBody = cardShown ?? leaving;

  // A press that stays put is a click and talks; one that moves drags the window, natively, so it follows the
  // pointer smoothly. Rust keeps where it is let go, or throws it on when it is let go moving (`onThrown`).
  // The press opens the microphone, so the live mode its click starts hears from the first word.
  const down = (e: ReactPointerEvent) => {
    if (e.button !== 0) return;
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
    void invoke("plugin:window|start_dragging", { label: "avatar" }).catch(ignore);
  };
  const up = () => {
    if (!press.current) return;
    const { talk } = press.current;
    press.current = null;
    if (talk) void pressed.current.then(() => invoke("avatar_talk")).catch(ignore);
  };

  if (shown.shape === "tab") {
    return <div ref={root} className={`av tabbed ${corner.side}`}>
      <button className="atab" id="tab" aria-label="Show Thingy" onClick={() => void invoke("avatar_tuck", { tucked: false }).catch(ignore)} onContextMenu={e => { e.preventDefault(); void invoke("avatar_menu").catch(ignore); }}><i /></button>
    </div>;
  }

  const behind = asks.current.count - 1;
  const grant = /for a routine$|^install /.test(waiting?.approval.action ?? "");
  const shownAsk = waiting ? askedCard(waiting.approval) : null;
  const fields = shownAsk?.fields.slice(0, 3) ?? [];
  const more = (shownAsk?.fields.length ?? 0) - fields.length;
  const replying = !view?.title && (view?.phase === "thinking" || view?.phase === "speaking");
  const pill = lines && pillView && top ? { mode: lines.mode, hears: hears(pillView), status: top.status, holdOnly: pillView.hold_only } : null;
  const cell = <div className={`acell${live.current && view?.phase === "holding" ? " hold" : ""}`} id="robot" ref={robot} data-mood={shown.mood} role="button" aria-label={live.current ? "Talk to Thingy, or stop it" : "Talk to Thingy"}
    onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={() => { press.current = null; }}
    onContextMenu={e => { e.preventDefault(); press.current = null; void invoke("avatar_menu").catch(ignore); }}>
    <Robot mood={shown.mood} />
    {ring && <span key={ring.key} className="asoon" id="ring" aria-hidden="true" style={ringStyle(ring.ms)} />}
    {live.current && !pill && <button className="ox" id="x" aria-label={view?.title ? "Stop the voice note" : replying ? "Cancel the reply" : "Leave live mode"} onPointerDown={e => e.stopPropagation()} onPointerUp={e => e.stopPropagation()} onClick={e => { e.stopPropagation(); void invoke("cancel_live").catch(ignore); }}><CloseIcon/></button>}
  </div>;
  return <div ref={root} className={pill ? "av docked" : `av ${corner.side} ${corner.edge}`}>
    {pill && <Capsule mode={pill.mode} hears={pill.hears} status={pill.status} notch={notch} robot={cell} />}
    {pill && cardBody && <LiveCard key={cardBody.kind} body={cardBody} leaving={!cardShown}
      holdOnly={pill.holdOnly} onDismiss={() => { if (key) setGone(key); }} onHold={setHeld} />}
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

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>; }
