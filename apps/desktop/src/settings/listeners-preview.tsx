import { useEffect, useRef, useState } from "react";
import { Channel, invoke } from "../ui/tauri.ts";
import { FormRow, Spinner } from "../ui/kit.tsx";
import {
  MAX_VALUES, NEW_PREVIEW, checkPreview, heard, usesField, withFieldUse,
  type FieldUse, type HeardField, type ListenerDraft, type ListenerError, type Preview, type PreviewEvent,
} from "./listeners-state.ts";

const USES: readonly (readonly [FieldUse, string, string])[] = [
  ["condition", "Only when", "Start only when this field has this value"],
  ["watch", "On change", "Start when this field changes"],
  ["id_field", "Event id", "This field tells events apart"],
  ["include", "Share", "Share only the picked fields with the routine"],
];

/// What the source sends, live, with each field to pick for the rules below it.
export function ListenerPreview({ draft, busy, change, refuse }: { draft: ListenerDraft; busy: boolean; change(draft: ListenerDraft): void; refuse(error: ListenerError | null): void }) {
  const [preview, setPreview] = useState<Preview | null>(null);
  // Events of a look that was stopped or replaced may still come.
  const look = useRef(0);
  const running = preview !== null && preview.state !== "ended";

  const stop = () => {
    look.current++;
    void invoke("stop_listener_preview").catch(error => console.warn("stopping a preview:", error));
  };
  useEffect(() => stop, []);

  const start = () => {
    const checked = checkPreview(draft);
    if (checked.kind !== "send") { refuse(checked.kind === "invalid" ? checked.error : null); return; }

    refuse(null);
    const mine = ++look.current;
    const tell = (event: PreviewEvent) => { if (mine === look.current) setPreview(shown => heard(shown ?? NEW_PREVIEW, event)); };
    const channel = new Channel<PreviewEvent>();
    channel.onmessage = tell;
    setPreview(NEW_PREVIEW);
    invoke("preview_listener", { source: checked.request, onEvent: channel }).catch((error: unknown) => tell({ ended: { why: String(error) } }));
  };

  return <FormRow title="Live view" id={null} error="" note={preview === null ? "See what the stream sends, and pick what should wake Thingy. Nothing is saved." : null}>
    <div className="dlisten" role="group" aria-label="Live view">
      <div className="dlisten-top">
        {running
          ? <button type="button" className="dbtn small" onClick={() => { stop(); setPreview(shown => shown && { ...shown, state: "ended", why: "" }); }}>Stop</button>
          : <button type="button" className="dbtn small" disabled={busy} onClick={start}>{preview === null ? "Listen now" : "Listen again"}</button>}
        {preview !== null && <span className="dmuted" role="status">{running && <Spinner />} {statusText(preview)}</span>}
      </div>
      {preview !== null && preview.fields.length > 0 && <div className="dlisten-fields">
        {preview.fields.map(field => <div className="dlisten-field" role="group" aria-label={field.path} key={field.path}>
          <span className="tt"><b className="dmono">{field.path}</b><small className="dmono">{String(field.value)}</small>{field.values.length > 1 && <small>{valuesText(field)}</small>}</span>
          <span className="dlisten-uses">{USES.map(([use, label, title]) => <button key={use} type="button" title={title} aria-pressed={usesField(draft, use, field.path)} disabled={busy} onClick={() => change(withFieldUse(draft, use, field))}>{label}</button>)}</span>
        </div>)}
      </div>}
      {preview !== null && preview.messages > 0 && preview.fields.length === 0 && <pre className="dmono dlisten-text">{preview.latest}</pre>}
    </div>
  </FormRow>;
}

function statusText({ state, why, messages }: Preview): string {
  const count = messages === 1 ? "1 message" : `${messages} messages`;
  switch (state) {
    case "connecting": return "Connecting…";
    case "listening": return messages === 0 ? "Connected. Waiting for the first message." : `Listening. ${count}.`;
    case "ended": return why === "" ? `Stopped. ${count}.` : `Stopped: ${why}. ${count}.`;
  }
}

const valuesText = (field: HeardField) => field.values.length === MAX_VALUES ? `${MAX_VALUES} or more values` : `${field.values.length} values so far`;
