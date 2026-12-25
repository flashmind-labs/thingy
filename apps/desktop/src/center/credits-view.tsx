import { useEffect, useRef } from "react";
import { providerMark } from "../ui/icons.tsx";
import {
  asOf,
  charactersLeft,
  charactersUsed,
  chatGptPlanLabel,
  CREDITS_PAGE,
  elevenLabsTitle,
  pillLabel,
  resetName,
  spentLine,
  WARN_USED,
  type UsagePillState,
  type UsageSection,
} from "./credits-state.ts";

interface Props {
  state: UsagePillState;
  open: boolean;
  at: number;
  sections: UsageSection[];
  toggle(): void;
  openUrl(url: string): void;
}

function Mark({ provider }: { provider: "openrouter" | "elevenlabs" | "chatgpt" | "google" }) {
  const svg = providerMark(provider);
  return svg ? <span className="cr-mk">{svg}</span> : null;
}

/// The header's usage pill and popover: OpenRouter credits, ElevenLabs
/// character quota, connected ChatGPT plan info, and chat/account spend.
export function CreditsView({ state, open, at, sections, toggle, openUrl }: Props) {
  const now = Date.now();
  const primaryLink = useRef<HTMLButtonElement>(null);
  // Opened, the primary action link takes focus: Enter opens the page, Esc closes.
  useEffect(() => { if (open) primaryLink.current?.focus(); }, [open]);

  const { openrouter, elevenlabs, chatgpt, googleUsageUrl } = state;
  const elUsed = elevenlabs ? charactersUsed(elevenlabs) : 0;
  const elTier = elevenlabs?.tier ? elevenlabs.tier.charAt(0).toUpperCase() + elevenlabs.tier.slice(1) : "";
  const spent = openrouter ? spentLine(openrouter) : "";

  return <>
    <button
      type="button"
      className="cr-pill"
      title={state.dialogLabel}
      aria-label={state.ariaLabel}
      aria-expanded={open}
      onClick={toggle}
    >
      {openrouter && <span className="cr-item" title={pillLabel(openrouter)}>
        <Mark provider="openrouter" />
        <span><b>{openrouter.short}</b> left</span>
      </span>}
      {elevenlabs && <span className="cr-item" title={elevenLabsTitle(elevenlabs, now)}>
        <Mark provider="elevenlabs" />
        <span><b className={elUsed > WARN_USED ? "warn" : ""}>{charactersLeft(elevenlabs)}</b> left</span>
      </span>}
      {!openrouter && !elevenlabs && chatgpt && <span className="cr-item" title={chatGptPlanLabel(chatgpt.plan)}>
        <Mark provider="chatgpt" />
        <span><b>{chatGptPlanLabel(chatgpt.plan)}</b></span>
      </span>}
      {!openrouter && !elevenlabs && !chatgpt && googleUsageUrl && <span className="cr-item" title="Google AI usage">
        <Mark provider="google" />
        <span><b>Google AI</b></span>
      </span>}
    </button>

    {open && <div className="cr-pop" role="dialog" aria-label={state.dialogLabel}>
      {openrouter && <section className="cr-card">
        <h5><span><Mark provider="openrouter" />OpenRouter credits</span><span>{asOf(at, now)}</span></h5>
        <div className="cr-row"><span>Balance</span><span>{openrouter.remaining} remaining</span></div>
        {spent && <div className="cr-row"><small /><small>{spent}</small></div>}
      </section>}

      {elevenlabs && <section className="cr-card">
        <h5><span><Mark provider="elevenlabs" />{["ElevenLabs", elTier].filter(Boolean).join(" · ")}</span><span>{asOf(at, now)}</span></h5>
        <div className="cr-lim">
          <span>Characters</span>
          <small>{elUsed}% used{elevenlabs.resets_at !== null ? ` · resets ${resetName(elevenlabs.resets_at, now)}` : ""}</small>
          <span className="bar"><i className={elUsed > WARN_USED ? "warn" : ""} style={{ width: `${elUsed}%` }} /></span>
        </div>
        <div className="cr-row">
          <small>{Math.max(0, elevenlabs.limit - elevenlabs.used).toLocaleString("en")} left</small>
          <small>{elevenlabs.used.toLocaleString("en")} / {elevenlabs.limit.toLocaleString("en")}</small>
        </div>
      </section>}

      {(openrouter || chatgpt || googleUsageUrl) && <div className="cr-acts">
        {openrouter && <button type="button" ref={primaryLink} className="cr-open" onClick={() => openUrl(CREDITS_PAGE)}>Open OpenRouter credits</button>}
        {chatgpt && <button
          type="button"
          ref={openrouter ? undefined : primaryLink}
          className="cr-open"
          onClick={() => openUrl(chatgpt.usage_url)}
        ><Mark provider="chatgpt" />ChatGPT usage</button>}
        {googleUsageUrl && <button
          type="button"
          ref={openrouter || chatgpt ? undefined : primaryLink}
          className="cr-open"
          onClick={() => openUrl(googleUsageUrl)}
        ><Mark provider="google" />Google AI usage</button>}
      </div>}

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
    </div>}
  </>;
}
