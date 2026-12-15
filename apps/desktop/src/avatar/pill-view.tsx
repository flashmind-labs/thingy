import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { AppLogo, useAppName } from "../chat/applogo-view.tsx";
import { invoke } from "../ui/tauri.ts";
import { cardHint, rowHeading, rowLine, rowTime, type CardBody, type Mode, type Row, type Status } from "./pill-state.ts";

const ignore = () => {};

/// The notch of the screen live mode docked on, in CSS pixels.
export interface Notch { width: number; height: number }

/// The capsule's size around the notch, or hanging from the top edge of a screen with none.
const capsuleStyle = (notch: Notch | null): CSSProperties & Record<"--notch-w" | "--notch-h", string> => ({
  "--notch-w": `${notch ? Math.round(notch.width) : 0}px`,
  "--notch-h": `${notch ? Math.round(notch.height) : 32}px`,
});

/// Live mode's capsule at the top of the screen, black like the notch it grows out of: the robot on its left, the
/// voice's level on its right, and under them a status line while Thingy works. The robot talks or stops, as it does
/// anywhere; the x that shows on hover leaves live mode. Nothing in it takes the keyboard.
export function Capsule({ mode, hears, status, notch, robot }: { mode: Mode; hears: boolean; status: Status | null; notch: Notch | null; robot: ReactNode }) {
  const app = status?.kind === "step" ? status.app : null;
  return <div className={`lpill ${mode}${notch ? " notched" : ""}${status ? " busy" : ""}`} id="pill" role="region" aria-label="Live mode" style={capsuleStyle(notch)}>
    <div className="lprow">
      <span className="lpside lpleft">
        <span className={app ? "lprobot away" : "lprobot"}>{robot}</span>
        {app && <AppLogo app={app} />}
      </span>
      <span className="lpnotch" />
      <span className="lpside lpright">
        {status ? <Dots /> : <Wave on={hears} />}
        <button className="lpx" id="leave" aria-label="Leave live mode" title="Leave live mode" onClick={() => void invoke("leave_live_now").catch(ignore)}><CloseIcon /></button>
      </span>
    </div>
    {status && <div className={`lpstatus ${status.kind}${status.kind === "toast" && status.bad ? " bad" : ""}`} id="line" role="status" aria-live="polite">
      {status.kind === "waiting" ? "Waiting for your OK" : status.text}
    </div>}
  </div>;
}

/// The voice's level as six bars, read from `--lvl` on the page, flat while nothing listens or speaks.
function Wave({ on }: { on: boolean }) {
  return <span className={`lpwave${on ? " on" : ""}`} aria-hidden="true">{[0, 1, 2, 3, 4, 5].map(i => <i key={i} />)}</span>;
}

/// Thingy is at work: dots that pulse in turn.
function Dots() {
  return <span className="lpdots" aria-hidden="true">{[0, 1, 2, 3, 4, 5].map(i => <i key={i} />)}</span>;
}

/// The card under the capsule: what the user says as they say it, or Thingy's reply with the rows its steps found.
/// A row opens its details in the card, with Back to the list. A click anywhere else dismisses it; hovering keeps it.
export function LiveCard({ body, leaving, holdOnly, onDismiss, onHold }: { body: CardBody; leaving: boolean; holdOnly: boolean; onDismiss: () => void; onHold: (held: boolean) => void }) {
  const [open, setOpen] = useState<Row | null>(null);
  // A card that goes from under the pointer never hears it leave.
  useEffect(() => () => onHold(false), [onHold]);
  const rows = body.kind === "reply" ? body.rows : [];
  const shown = open && rows.includes(open) ? open : null;
  return <div className={`lcard${leaving ? " out" : ""}${shown ? " detail" : ""}`} id="card" role="region" aria-label={shown ? rowHeading(shown.kind) : "Thingy's reply"}
    onClick={onDismiss} onMouseEnter={() => onHold(true)} onMouseLeave={() => onHold(false)}>
    {shown ? <Detail row={shown} /> : <>
      {body.kind === "hearing" && <p className="lctext heard" id="heard">{body.words}{body.partial && <span className="pt">{body.partial}</span>}</p>}
      {body.kind === "said" && <p className="lctext said" id="said">{body.text}</p>}
      {body.kind === "reply" && body.text && <p className={`lctext reply${body.streaming ? " live" : ""}`} id="reply">{body.text}</p>}
      {rows.length > 0 && <div className="lcrows">{rows.map((row, i) => <button key={i} className="lcrow" onClick={e => { e.stopPropagation(); setOpen(row); }}>
        <RowIcon row={row} />
        <span className="lcrowtext"><b>{row.title}</b>{rowLine(row) && <small>{rowLine(row)}</small>}</span>
      </button>)}</div>}
    </>}
    <div className="lcfoot">
      {shown ? <button className="lcback" onClick={e => { e.stopPropagation(); setOpen(null); }}>Back</button> : <span />}
      <span className="lchint">{cardHint(holdOnly)}</span>
      <button className="lcx" aria-label="Dismiss" title="Dismiss" onClick={e => { e.stopPropagation(); onDismiss(); }}><CloseIcon /></button>
    </div>
  </div>;
}

/// A row's details: its app and kind, its title and time, who is in it and what else it says, and a way to open it.
function Detail({ row }: { row: Row }) {
  const app = useAppName(row.app ?? "");
  const time = rowTime(row);
  const people = row.kind === "mail" ? [] : row.people;
  const source = row.app ? app : row.kind === "product" ? row.subtitle : null;
  const head = [source, people.length > 0 ? `${people.length} ${people.length === 1 ? "guest" : "guests"}` : null].filter(Boolean).join(" · ");
  const url = row.url;
  return <div className="lcdetail">
    <div className="lchead"><RowIcon row={row} /><span><b>{rowHeading(row.kind)}</b>{head && <small>{head}</small>}</span></div>
    <h3 className="lctitle">{row.title}</h3>
    {time && <p className="lctime"><b>{time.time}</b><small>{time.day}</small></p>}
    {row.kind === "mail" && row.subtitle && <p className="lcfrom">From {row.subtitle}</p>}
    {row.kind !== "mail" && row.kind !== "product" && row.subtitle && <p className="lcfrom">{row.subtitle}</p>}
    {people.length > 0 && <div className="lcpeople"><small>Guests</small>{people.map(person => <span key={person}><i>{person[0]?.toUpperCase()}</i>{person}</span>)}</div>}
    {row.facts.map((fact, i) => <p key={i} className="lcfact">{fact}</p>)}
    {url && <button className="lcopen" onClick={e => { e.stopPropagation(); void invoke("open_url", { url }).catch(ignore); }}><OpenIcon />{row.app ? `Open in ${app}` : "Open"}</button>}
  </div>;
}

/// The app a row came from, its picture, or Thingy's own mark for it.
function RowIcon({ row }: { row: Row }) {
  if (row.app) return <span className="lcicon"><AppLogo app={row.app} /></span>;
  if (row.image) return <span className="lcicon pic"><img src={row.image} alt="" /></span>;
  return <span className={`lcicon mark ${row.kind}`}>{row.title[0]?.toUpperCase()}</span>;
}

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>; }
function OpenIcon() { return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round"><path d="M7 17L17 7M8 7h9v9" /></svg>; }
