import { useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { AppLogo, useAppName } from "../chat/applogo-view.tsx";
import { webUrl } from "../share/held-picture.ts";
import { Icon, type IconName } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { leadFit, leadText, replyHint, rowHeading, rowLine, rowTime, STARTING, WAITING, type Island, type Lead, type Mode, type Row, type RowKind, type Trail } from "./pill-state.ts";

const ignore = () => {};

/// The notch of the screen live mode docked on, in CSS pixels.
export interface Notch { width: number; height: number }

/// The capsule's size: as tall as the notch and wide around it, or as tall as the menu bar on a screen with none.
const capsuleStyle = (notch: Notch | null): CSSProperties & Record<"--notch-w" | "--notch-h", string> => ({
  "--notch-w": `${notch ? Math.round(notch.width) : 0}px`,
  "--notch-h": `${notch ? Math.round(notch.height) : 24}px`,
});

/// Live mode's capsule: the notch grown sideways, the same black and height. Left of the notch it says what is
/// going on, right of it the voice's level or how far a task got. Words too long for the left side show whole
/// under the line, wrapping, the capsule grown downward; a reply with results grows it too, with compact rows, and a
/// row opens its details there, with Back to the list. A click on the reply or the grown part dismisses the reply;
/// the x that shows on hover leaves live mode. Nothing in it takes the keyboard.
export function Capsule({ mode, island, notch, robot, holdOnly, onDismiss, onHold }: {
  mode: Mode; island: Island; notch: Notch | null; robot: ReactNode; holdOnly: boolean; onDismiss: () => void; onHold: (held: boolean) => void;
}) {
  const [open, setOpen] = useState<Row | null>(null);
  const { lead, trail, rows } = island;
  const shown = open && rows.includes(open) ? open : null;
  const grown = rows.length > 0;
  const stopped = lead.kind === "stopped";
  const text = leadText(lead);
  const [line, width] = useLineWidth(text);
  const below = text !== null && leadFit(text, width) === "below";
  const dismiss = lead.kind === "reply" ? onDismiss : undefined;
  return <div className={`lpill ${mode}${notch ? " notched" : ""}${grown ? " grown" : ""}${below ? " tall" : ""}${stopped ? " stopped" : ""}`} id="pill" role="region" aria-label="Live mode"
    style={capsuleStyle(notch)} onMouseEnter={() => onHold(true)} onMouseLeave={() => onHold(false)}>
    <div className="lprow">
      <span className="lpside lpleft" onClick={dismiss}><LeadView lead={lead} robot={robot} words={!below} /></span>
      <span className="lpnotch" />
      <span className="lpside lpright">
        <TrailView trail={trail} />
        <button className="lpx" id="leave" aria-label="Leave live mode" title="Leave live mode" onClick={() => void invoke("leave_live_now").catch(ignore)}><CloseIcon /></button>
      </span>
    </div>
    {below && <Body lead={lead} onClick={dismiss} />}
    {grown && <div className="lpgrown" id="card" role="region" aria-label={shown ? rowHeading(shown.kind) : "What Thingy found"} onClick={onDismiss}>
      {shown ? <Detail row={shown} /> : <div className="lprows">{rows.map((row, i) => <button key={i} className="lprowitem" onClick={e => { e.stopPropagation(); setOpen(row); }}>
        <RowIcon row={row} /><span className="lpt">{row.title}</span><span className="lpm">{rowLine(row)}</span>
      </button>)}</div>}
      <div className="lpfoot">
        {shown ? <button className="lpback" onClick={e => { e.stopPropagation(); setOpen(null); }}>Back</button> : <span>{replyHint(holdOnly)}</span>}
        <span>click to dismiss</span>
      </div>
    </div>}
    {text !== null && <span className="lpmeasure" ref={line} aria-hidden="true">{text}</span>}
  </div>;
}

/// A ref for an unseen copy of `text` on one line, and its width in CSS pixels, or null until it is measured.
function useLineWidth(text: string | null): [RefObject<HTMLSpanElement | null>, number | null] {
  const line = useRef<HTMLSpanElement>(null);
  const [found, setFound] = useState<{ text: string; width: number } | null>(null);
  useLayoutEffect(() => {
    const width = line.current?.scrollWidth;
    if (text !== null && width !== undefined && (found?.text !== text || found.width !== width)) setFound({ text, width });
  }, [text, found]);
  return [line, found?.text === text ? found.width : null];
}

/// Words too long for the line, whole under it. Words still coming in keep their newest in view.
function Body({ lead, onClick }: { lead: Lead; onClick: (() => void) | undefined }) {
  const body = useRef<HTMLDivElement>(null);
  const text = leadText(lead);
  const coming = lead.kind === "hearing" || (lead.kind === "reply" && lead.streaming);
  useLayoutEffect(() => { if (coming && body.current) body.current.scrollTop = body.current.scrollHeight; }, [coming, text]);
  return <div className="lpbody" ref={body} onClick={onClick}><LeadWords lead={lead} /></div>;
}

/// Left of the notch: the dot and the robot, or what is going on with its words, unless `words` is false and they
/// show under the line.
function LeadView({ lead, robot, words }: { lead: Lead; robot: ReactNode; words: boolean }) {
  const dot = (on: boolean) => <i className={on ? "lpdot" : "lpdot off"} aria-hidden="true" />;
  const said = words ? <LeadWords lead={lead} /> : null;
  const away = <span className="lprobot away">{robot}</span>;
  switch (lead.kind) {
    case "starting": return <><i className="lpspin" aria-hidden="true" />{said}{away}</>;
    // Green and breathing only once the microphone sends sound.
    case "ready": return <><i className={lead.on ? "lpdot ready" : "lpdot off"} id="ready" aria-hidden="true" /><span className="lprobot">{robot}</span></>;
    case "hearing":
    case "toast":
    case "reply": return <>{dot(true)}{said}{away}</>;
    case "working": return <>{lead.app ? <span className="lpapp"><AppLogo app={lead.app} /></span> : <i className="lpspin" aria-hidden="true" />}{said}{away}</>;
    case "waiting": return <><i className="lpspin" aria-hidden="true" />{said}{away}</>;
    case "stopped": return <>{dot(false)}{said}{away}</>;
  }
}

/// The user's words, what Thingy does, or its reply, with their look.
function LeadWords({ lead }: { lead: Lead }) {
  switch (lead.kind) {
    case "ready": return null;
    case "starting": return <span className="lptext dim" id="line" role="status">{STARTING}</span>;
    case "hearing": return <span className="lptext" id="line">{lead.words}{lead.partial && <span className="pt">{lead.partial}</span>}</span>;
    case "working": return <span className="lptext" id="line" role="status">{lead.text}</span>;
    case "waiting": return <span className="lptext" id="line" role="status">{WAITING}</span>;
    case "toast": return <span className={`lptext${lead.bad ? " bad" : ""}`} id="line" role="status">{lead.text}</span>;
    case "stopped": return <span className="lptext dim" id="line" role="status">{lead.text}</span>;
    case "reply": return <span className={`lptext reply${lead.streaming ? " live" : ""}`} id="reply">{lead.text}</span>;
  }
}

/// Right of the notch: the voice's level as bars, flat while nothing listens, or a task's steps done of all.
function TrailView({ trail }: { trail: Trail }) {
  switch (trail.kind) {
    case "bars": return <span className={`lpwave${trail.on ? " on" : ""}`} aria-hidden="true">{[0, 1, 2, 3, 4].map(i => <i key={i} />)}</span>;
    case "progress": return <span className="lpcount" id="progress" aria-label={`Step ${trail.done} of ${trail.total}`}>{trail.done}/{trail.total}</span>;
    case "none": return null;
  }
}

/// A row's details: its app and kind, its title and time, who is in it and what else it says, and a way to open it.
function Detail({ row }: { row: Row }) {
  const app = useAppName(row.app ?? "");
  const time = rowTime(row);
  const people = row.kind === "mail" ? [] : row.people;
  const source = row.app ? app : row.kind === "product" ? row.subtitle : null;
  const head = [source, people.length > 0 ? `${people.length} ${people.length === 1 ? "guest" : "guests"}` : null].filter(Boolean).join(" · ");
  const url = row.url;
  return <div className="lpdetail">
    <div className="lphead"><RowIcon row={row} /><b>{rowHeading(row.kind)}</b>{head && <small>{head}</small>}</div>
    <div className="lptitle">{row.title}</div>
    {time && <div className="lptime"><b>{time.time}</b> <small>{time.day}</small></div>}
    {row.kind !== "product" && row.subtitle && <div className="lpsub">{row.kind === "mail" ? `From ${row.subtitle}` : row.subtitle}</div>}
    {people.length > 0 && <div className="lppeople">{people.map(person => <span key={person}><i>{person[0]?.toUpperCase()}</i>{person}</span>)}</div>}
    {row.facts.map((fact, i) => <p key={i} className="lpfact">{fact}</p>)}
    {url && <button className="lpopen" onClick={e => { e.stopPropagation(); void invoke("open_url", { url }).catch(ignore); }}><OpenIcon />{row.app ? `Open in ${app}` : ["Open", webUrl(url)?.host].filter(Boolean).join(" ")}</button>}
  </div>;
}

/// The mark of a row with neither an app nor a picture, by what it is.
const KIND_MARKS: Record<RowKind, IconName> = { event: "cal", mail: "mail", place: "place", product: "bag", other: "doc" };

/// The logo of the app a row came from, its picture, or the mark of its kind.
function RowIcon({ row }: { row: Row }) {
  if (row.app) return <span className="lpic"><AppLogo app={row.app} /></span>;
  if (row.image) return <span className="lpic pic"><img src={row.image} alt="" /></span>;
  return <span className="lpic mark"><Icon name={KIND_MARKS[row.kind]} size={11} /></span>;
}

function CloseIcon() { return <svg width="8" height="8" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>; }
function OpenIcon() { return <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round"><path d="M7 17L17 7M8 7h9v9" /></svg>; }
