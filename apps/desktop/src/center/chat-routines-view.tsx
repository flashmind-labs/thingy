import { useEffect, useRef, type Ref } from "react";
import { Icon, type IconName } from "../ui/icons.tsx";
import { isRunning, routineWhen, type Cron } from "../lists/routines.ts";
import { nextRunText, type ChatRoutinesPill } from "./chat-routines-state.ts";

type Shown = Extract<ChatRoutinesPill, { kind: "shown" }>;

export type ChatRoutineAction = "run" | "toggle" | "edit" | "delete" | "confirm-delete" | "cancel-delete";

interface Props {
  pill: Shown;
  routines: readonly Cron[];
  open: boolean;
  busyId: string | null;
  running: readonly string[];
  confirmId: string | null;
  error: string;
  toggle(): void;
  act(action: ChatRoutineAction, routine: Cron): void;
}

/// The chat header's routine pill and, open, its popover showing each routine
/// attached to the open chat with quick actions.
export function ChatRoutinesView({ pill, routines, open, busyId, running, confirmId, error, toggle, act }: Props) {
  const firstButton = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (open) firstButton.current?.focus(); }, [open]);

  return <>
    <button
      type="button"
      className={`rt-pill${pill.active ? " live" : ""}`}
      title={pill.title}
      aria-label={pill.title}
      aria-expanded={open}
      onClick={toggle}
    >
      {pill.active && <span className="rt-dot" aria-hidden="true" />}
      <Icon name="rout" size={13} />
      <span>{pill.text}</span>
    </button>
    {open && <div className="rt-pop" role="dialog" aria-label="Chat routines">
      <h5>
        <span>{routines.length === 1 ? "Routine in this chat" : `${routines.length} routines in this chat`}</span>
      </h5>
      <div className="rt-list">
        {routines.map((routine, index) => {
          const busy = busyId === routine.id;
          const active = isRunning(routine, running);
          const confirming = confirmId === routine.id;
          const next = nextRunText(routine);
          const when = routineWhen(routine.schedule);
          return <div key={routine.id} className={`rt-item${routine.enabled ? "" : " paused"}`}>
            <div className="rt-head">
              <b title={routine.label}>{routine.label}</b>
              {active && <span className="rt-tag">Running</span>}
              {!routine.enabled && <span className="rt-tag">Paused</span>}
            </div>
            <div className="rt-meta">
              <span>{when}</span>
              {next && next !== "Paused" && <span>{next}</span>}
            </div>
            {routine.prompt && <p className="rt-prompt" title={routine.prompt}>{routine.prompt}</p>}
            <div className="rt-acts">
              {confirming ? <>
                <button type="button" className="dbtn warn" disabled={busy} onClick={() => act("confirm-delete", routine)}>Delete routine</button>
                <button type="button" className="dbtn quiet" disabled={busy} onClick={() => act("cancel-delete", routine)}>Cancel</button>
              </> : <>
                <IconAction ref={index === 0 ? firstButton : undefined} icon="play" label={active ? "Running…" : "Run now"} disabled={busy || active} onClick={() => act("run", routine)} />
                <IconAction icon={routine.enabled ? "pause" : "loop"} label={routine.enabled ? "Pause" : "Resume"} disabled={busy} onClick={() => act("toggle", routine)} />
                <IconAction icon="edit" label="Edit" disabled={busy} onClick={() => act("edit", routine)} />
                <IconAction icon="remove" label="Delete" warn disabled={busy} onClick={() => act("delete", routine)} />
              </>}
            </div>
          </div>;
        })}
      </div>
      {error && <div className="rt-err" role="alert">{error}</div>}
    </div>}
  </>;
}

interface IconActionProps {
  ref?: Ref<HTMLButtonElement>;
  icon: IconName;
  label: string;
  warn?: boolean;
  disabled: boolean;
  onClick(): void;
}

function IconAction({ ref, icon, label, warn = false, disabled, onClick }: IconActionProps) {
  return <button ref={ref} type="button" className={`dbtn quiet rt-icon${warn ? " warn" : ""}`} title={label} aria-label={label} disabled={disabled} onClick={onClick}><Icon name={icon} size={14} /></button>;
}
