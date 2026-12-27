// Shared building blocks of the window and the bar.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Icon, type IconName } from "./icons.tsx";
import { copy } from "./parts.ts";
import { commandKey, MOBILE, WINDOWS } from "./platform.ts";

/// A spinner: the ring (`dspin`), or the small running dot (`drun`) with
/// `dot`. A `label` makes it an image screen readers announce. It starts at
/// the page clock's point in the turn, so one drawn again goes on where the
/// last left off instead of starting over.
export function Spinner({ dot = false, className, label, title }: { dot?: boolean; className?: string; label?: string; title?: string }) {
  const [style] = useState(spinPhase);
  return <span className={`${dot ? "drun" : "dspin"}${className ? ` ${className}` : ""}`} style={style} role={label ? "img" : undefined} aria-label={label} title={title} />;
}

/// One turn of `spin` in style.css.
const SPIN_MS = 800;

/// How far into the turn every spinner is now, as a delay that starts a new one there.
export const spinPhase = () => ({ animationDelay: `${-Math.round(performance.now() % SPIN_MS)}ms` });

/// A button that copies `text` and reads "Copied" for a moment, then `label` again.
export function CopyButton({ text, label = "Copy", className = "dbtn", id }: { text: string; label?: ReactNode; className?: string; id?: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1200);
    return () => clearTimeout(timer);
  }, [copied]);

  return <button type="button" className={className} id={id} onClick={() => { void copy(text).then(() => setCopied(true), error => console.warn("copying:", error)); }}>{copied ? "Copied" : label}</button>;
}

/// One row of a form: the label on the left, its control on the right, and what is
/// wrong or worth knowing under the control. `id` names the control the label is for.
export function FormRow({ title, id, error, note, children }: { title: string; id: string | null; error: string; note: ReactNode; children: ReactNode }) {
  return <div className={`dfrow${error ? " err" : ""}`}>
    {id === null ? <span className="dfrow-label">{title}</span> : <label className="dfrow-label" htmlFor={id}>{title}</label>}
    <div className="dfrow-body">{children}{error && <small className="derr" role="alert">{error}</small>}{note && <small className="dmuted">{note}</small>}</div>
  </div>;
}

/// An action shown as an icon, named by its tooltip.
export function IconAction({ icon, label, disabled, run }: { icon: IconName; label: string; disabled: boolean; run(): void }) {
  return <button type="button" className="dbtn quiet small" aria-label={label} title={label} disabled={disabled} onClick={run}><Icon name={icon} size={13} /></button>;
}

/// Copies `text`; its icon is a check for a moment after.
export function CopyAction({ label, text }: { label: string; text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1200);
    return () => clearTimeout(timer);
  }, [copied]);

  return <IconAction icon={copied ? "check" : "copy"} label={copied ? "Copied" : label} disabled={false}
    run={() => { void copy(text).then(() => setCopied(true), error => console.warn("copying:", error)); }} />;
}

/// The end of a form: what the server answered, Cancel, unless it is null, and the button that sends it.
/// `busy` says what is happening in place of the buttons. ⌘↵ in any field sends the form, as Return adds a line in some.
export function FormEnd({ submit, busy, ready, error, cancel }: { submit: string; busy: string | null; ready: boolean; error: string; cancel: (() => void) | null }) {
  const end = useRef<HTMLDivElement>(null), send = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const form = end.current?.closest("form");
    if (!form) return;

    const keys = (event: KeyboardEvent) => {
      if (event.key !== "Enter" || !commandKey(event)) return;
      event.preventDefault();
      if (!event.repeat) send.current?.click();
    };
    form.addEventListener("keydown", keys);
    return () => form.removeEventListener("keydown", keys);
  }, []);

  return <div className="dfrows-end" ref={end}>
    {error && <span className="derr" role="alert">{error}</span>}
    {busy !== null ? <span className="dmuted"><Spinner /> {busy}</span>
      : <>{cancel && <button type="button" className="dbtn quiet" onClick={cancel}>Cancel</button>}<button ref={send} type="submit" className="dbtn pri" title={MOBILE ? undefined : WINDOWS ? "Ctrl+Enter" : "⌘↵"} disabled={!ready}>{submit}</button></>}
  </div>;
}

/// A choice between a few options, side by side.
export function Segments<T extends string>({ title, options, value, disabled, pick }: { title: string; options: readonly (readonly [T, string])[]; value: T; disabled(option: T): boolean; pick(option: T): void }) {
  return <div className="dsegs" role="radiogroup" aria-label={title}>{options.map(([option, label]) => <button key={option} type="button" role="radio" aria-checked={value === option} disabled={disabled(option)} onClick={() => { if (value !== option) pick(option); }}>{label}</button>)}</div>;
}
