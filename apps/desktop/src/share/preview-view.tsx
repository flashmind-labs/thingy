import { memo, useEffect, useMemo, useState } from "react";
import { esc, plural } from "../ui/format.ts";
import { invoke } from "../ui/tauri.ts";
import { clickOtherText, drawnHtml } from "./other-text.ts";
import type { SharedCopy, SharedText } from "./share-state.ts";

/// The messages drawn at first, and with each press of the button for more. A copy can hold thousands.
const SHOWN = 30;

/// The text of a shared chat, before it is sent or added. `whose` names who wrote its prompts.
export function Preview({ copy, whose }: { copy: SharedCopy; whose: string }) {
  const [shown, setShown] = useState(SHOWN);
  const left = copy.messages.length - shown;
  return <section className="shr-preview" aria-label="Preview" tabIndex={0} onClick={clickOtherText}>
    {copy.messages.slice(0, shown).map((message, index) => <Message key={index} message={message} whose={whose} />)}
    {left > 0 && <button type="button" className="dbtn small" onClick={() => setShown(shown + SHOWN)}>{`Show more (${plural(left, "message", "messages")} left)`}</button>}
  </section>;
}

/// The commands that draw Markdown and keep every card as code: the first keeps typed line breaks.
const MARKUP: Record<SharedText["from"], string> = { user: "prompt_markup", assistant: "document_html" };

const Message = memo(function Message({ message: { from, text }, whose }: { message: SharedText; whose: string }) {
  const [html, setHtml] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void invoke<unknown>(MARKUP[from], { text }).then(drawn => { if (active && typeof drawn === "string") setHtml(drawn); }, () => {});
    return () => { active = false; };
  }, [from, text]);

  // The text as written shows until its Markdown is drawn.
  const safe = useMemo(() => html === null ? esc(text).replaceAll("\n", "<br>") : drawnHtml(html, "shared"), [html, text]);
  return <div className={`shr-msg ${from}`}><b>{from === "user" ? whose : "Assistant"}</b><div className="shr-text" dangerouslySetInnerHTML={{ __html: safe }} /></div>;
});

/// The code both people compare, in its three groups.
export function Code({ code }: { code: string }) {
  return <output className="shr-code" aria-label="Code">{code.split("-").map((group, index) => <span key={index}>{index > 0 && <i>-</i>}{group}</span>)}</output>;
}
