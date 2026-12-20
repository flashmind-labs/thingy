// Shared building blocks of the window and the bar.
import { useEffect, useState, type ReactNode } from "react";
import { copy } from "./parts.ts";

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
