import { useEffect, useRef } from "react";
import { asOf, pillLabel, spentLine, type Balance, type UsageSection } from "./credits-state.ts";

type Shown = Extract<Balance, { kind: "shown" }>;

interface Props {
  shown: Shown;
  open: boolean;
  at: number;
  sections: UsageSection[];
  toggle(): void;
  openCredits(): void;
}

/// The header's balance pill and, open, its popover: the balance, what was
/// spent by the account, the open chat and its last reply, and a way to add credits.
export function CreditsView({ shown, open, at, sections, toggle, openCredits }: Props) {
  const spent = spentLine(shown);
  const link = useRef<HTMLButtonElement>(null);
  // Opened, the link takes the keys: Enter opens OpenRouter, Esc closes.
  useEffect(() => { if (open) link.current?.focus(); }, [open]);
  return <>
    <button type="button" className="cr-pill" title="OpenRouter credits" aria-label={pillLabel(shown)} aria-expanded={open} onClick={toggle}>
      OpenRouter <b>{shown.short}</b> left
    </button>
    {open && <div className="cr-pop" role="dialog" aria-label="OpenRouter credits">
      <h5><span>OpenRouter credits</span><span>{asOf(at, Date.now())}</span></h5>
      <div className="cr-row"><span>Balance</span><span>{shown.remaining} remaining</span></div>
      {spent && <div className="cr-row"><small /><small>{spent}</small></div>}
      {sections.map(section => <section key={section.title} className={section.title === "Last 24 hours" ? "cr-sec cr-stack" : "cr-sec"} aria-label={section.title}>
        <h6>{section.title}</h6>
        <table>
          <tbody>
            {section.rows.map(row => <tr key={row.label}>
              <th scope="row" title={row.label}>{row.label}</th>
              <td>{row.aside && <small>{row.aside}</small>}</td>
              <td>{row.value}</td>
            </tr>)}
          </tbody>
        </table>
      </section>)}
      <button type="button" ref={link} className="cr-open" onClick={openCredits}>Open OpenRouter credits</button>
    </div>}
  </>;
}
