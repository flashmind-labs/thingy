import type { Gauge } from "./context-state.ts";

const RADIUS = 6;
const AROUND = 2 * Math.PI * RADIUS;

/// The header's context gauge: a ring filled as far as the chat's context is
/// used, and the tokens used.
export function ContextView({ shown }: { shown: Extract<Gauge, { kind: "shown" }> }) {
  return <span className={`cx${shown.near ? " near" : ""}`} role="img" title={shown.title} aria-label={shown.label}>
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
      <circle className="cx-track" cx="8" cy="8" r={RADIUS} />
      <circle className="cx-fill" cx="8" cy="8" r={RADIUS} strokeDasharray={`${AROUND * shown.fraction} ${AROUND}`} transform="rotate(-90 8 8)" />
    </svg>
    {shown.used}
  </span>;
}
