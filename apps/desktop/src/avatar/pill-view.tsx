import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import type { Bubble, Mode } from "./pill-state.ts";

const ignore = () => {};

/// Live mode's pill at the top of the screen: the robot, one line beside it and a way out. The line is what the user
/// says as they say it, words still being heard greyed, then Thingy's reply in its place. Small while it only
/// listens. A dot by the robot stays lit while live mode hears, all the time Thingy works too. Nothing in it takes the keyboard, and only the robot and the leave button act, so a click on the line
/// leaves live mode running.
export function Pill({ mode, hears, line, robot }: { mode: Mode; hears: boolean; line: Bubble; robot: ReactNode }) {
  const small = line.kind === "hint";
  const box = useRef<HTMLDivElement>(null);
  // Past four lines the newest words stay in sight and the start is cut off above them.
  const [long, setLong] = useState(false);
  useLayoutEffect(() => {
    const text = box.current?.firstElementChild;
    if (box.current && text instanceof HTMLElement) setLong(text.offsetHeight > box.current.clientHeight);
  });
  return <div className={`lpill ${mode}${small ? " small" : ""}`} id="pill" role="region" aria-label="Live mode">
    {robot}
    <span className={`lpear${hears ? " on" : ""}`} role="status" aria-label={hears ? "Listening" : "Not listening"} title={hears ? "Listening" : "Not listening"} />
    <div ref={box} className={`lpsay ${line.kind}${long ? " long" : ""}`} id="line" aria-live="polite"><Line line={line} /></div>
    <button className="lpx" id="leave" aria-label="Leave live mode" title="Leave live mode" onClick={() => void invoke("leave_live_now").catch(ignore)}><CloseIcon /></button>
  </div>;
}

function Line({ line }: { line: Bubble }) {
  switch (line.kind) {
    case "hint": return <span className="lptext ph">{line.text}</span>;
    case "hearing": return <span className="lptext">{line.words}{line.partial && <span className="pt">{line.partial}</span>}</span>;
    case "said": return <span className="lptext said">{line.working && <i className="lpspin" />}{line.text}</span>;
    case "step": return <span className="lptext step"><i className="lpspin" />{line.text}</span>;
    case "reply": return <span className={`lptext reply${line.streaming ? " live" : ""}`}>{line.text}</span>;
    case "waiting": return <span className="lptext step">Waiting for your OK</span>;
    case "toast": return <span className={`lptext toast${line.bad ? " bad" : ""}`}>{line.text}</span>;
  }
}

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>; }
