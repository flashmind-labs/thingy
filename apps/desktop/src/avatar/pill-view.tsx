import type { ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { compact, compactLabel, type PanelLines, type ThingyLine, type YouLine } from "./pill-state.ts";

/// A toast standing in for Thingy's line; `bad` when it says why something failed.
export interface PillToast { text: string; bad: boolean }

const ignore = () => {};

/// Live mode's pill at the top of the screen: the robot at its left end, then what the user says and Thingy's
/// reply, and a way out. Small while it only listens. Nothing in it takes the keyboard, and only the robot and the
/// leave button act, so a click on the lines leaves live mode running.
export function Pill({ lines, toast, robot }: { lines: PanelLines; toast: PillToast | null; robot: ReactNode }) {
  const small = compact(lines, toast?.text ?? null);
  return <div className={`lpill ${lines.mode}${small ? " small" : ""}`} id="pill" role="region" aria-label="Live mode">
    {robot}
    {small
      ? <div className="lpone" id="listening" aria-live="polite"><span className="lpdot" aria-hidden="true" /><span>{compactLabel(lines)}</span></div>
      : <div className="lprows">
        {lines.you.kind !== "none" && <div className="lprow you" id="you" aria-live="polite"><span className="lpwho">You</span><You line={lines.you} /></div>}
        <div className="lprow thingy" id="thingy" aria-live="polite"><span className="lpwho">Thingy</span>{toast ? <span className={`lptext toast${toast.bad ? " bad" : ""}`}><span>{toast.text}</span></span> : <Thingy line={lines.thingy} />}</div>
      </div>}
    <button className="lpx" id="leave" aria-label="Leave live mode" title="Leave live mode" onClick={() => void invoke("leave_live_now").catch(ignore)}><CloseIcon /></button>
  </div>;
}

function You({ line }: { line: YouLine }) {
  switch (line.kind) {
    case "hint": return <span className="lptext ph">{line.text}</span>;
    case "hearing": return <span className="lptext">{line.words}{line.partial && <span className="pt">{line.partial}</span>}</span>;
    case "said": return <span className="lptext said">{line.text}</span>;
    case "none": return null;
  }
}

function Thingy({ line }: { line: ThingyLine }) {
  switch (line.kind) {
    case "none": return <span className="lptext ph">…</span>;
    case "thinking": return <span className="lptext step"><i className="lpspin" /><span>Thinking</span></span>;
    case "step": return <span className="lptext step"><i className="lpspin" /><span>{line.text}</span></span>;
    case "reply": return <span className={`lptext${line.streaming ? " live" : ""}`}>{line.text}</span>;
    case "waiting": return <span className="lptext step"><span>Waiting for your OK</span></span>;
  }
}

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>; }
