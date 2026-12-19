import { asOf, pillLabel, spentLine, type Balance } from "./credits-state.ts";

type Shown = Extract<Balance, { kind: "shown" }>;

/// The header's balance pill and, open, its popover.
export function CreditsView({ shown, open, at, toggle }: { shown: Shown; open: boolean; at: number; toggle(): void }) {
  const spent = spentLine(shown);
  return <>
    <button type="button" className="cr-pill" title="OpenRouter credits" aria-label={pillLabel(shown)} aria-expanded={open} onClick={toggle}>
      OpenRouter <b>{shown.short}</b> left
    </button>
    {open && <div className="cr-pop" role="dialog" aria-label="OpenRouter credits">
      <h5><span>OpenRouter credits</span><span>{asOf(at, Date.now())}</span></h5>
      <div className="cr-row"><span>Balance</span><span>{shown.remaining} remaining</span></div>
      {spent && <div className="cr-row"><small /><small>{spent}</small></div>}
    </div>}
  </>;
}
