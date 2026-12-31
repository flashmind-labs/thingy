import { useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { MOBILE } from "../ui/platform.ts";
import { Logo } from "./model-badge.tsx";
import { type KeyGuide, type MakerLogo } from "./models-state.ts";

/// One API key: what it is for, whether it is set, and a form to add, replace or remove it.
export function KeyRow(p: {
  /// Starts the ids of the row's controls.
  id: string;
  name: string;
  logo: MakerLogo;
  /// Names the box the key is typed in.
  label: string;
  about: string;
  line: string;
  placeholder: string;
  guide: KeyGuide | null;
  configured: boolean;
  canChange: boolean;
  /// This key is being saved or removed.
  busy: boolean;
  /// A key of the same section is, so no other change starts.
  locked: boolean;
  save(apiKey: string | null): Promise<boolean>;
  /// Under the row, such as a switch; null for none.
  footer: ReactNode;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const editing = p.canChange && draft !== null;

  const submit = async () => {
    const key = (draft ?? "").trim();
    if (key && await p.save(key)) setDraft(null);
  };

  const edit = editing && <>
    {p.guide && <KeySteps guide={p.guide} />}
    <form className="dkey-edit" onSubmit={event => { event.preventDefault(); void submit(); }}>
      <input
        type="password"
        className="dinput-sm"
        id={`${p.id}-input`}
        aria-label={p.label}
        placeholder={p.placeholder}
        autoComplete="off"
        spellCheck={false}
        autoFocus
        disabled={p.busy}
        value={draft}
        onChange={event => setDraft(event.currentTarget.value)}
      />
      <button type="submit" className={`dbtn${MOBILE ? " pri" : ""} small`} id={`${p.id}-save`} disabled={p.locked || !draft.trim()}>{p.busy ? "Saving…" : "Save"}</button>
      <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setDraft(null)}>Cancel</button>
    </form>
  </>;

  if (MOBILE) {
    const expanded = open || editing;
    const statusText = p.configured
      ? (p.line.includes("····") || p.line.includes("••••") ? p.line.slice(p.line.lastIndexOf("·") + 1).trim() : "Connected")
      : "Not set";
    return <div className="dprovider-m" role="group" aria-label={p.name}>
      <button type="button" className="dprovider-mhead" aria-expanded={expanded} onClick={() => setOpen(cur => !cur)}>
        <Logo logo={p.logo} />
        <span className="dprovider-mname">{p.name}</span>
        <span className={`dprovider-mpill${p.configured ? " on" : ""}`}>
          <span className="dprovider-mdot" />
          {statusText}
        </span>
        <svg className={`dprovider-mchev${expanded ? " open" : ""}`} width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>
      </button>
      {expanded && <div className="dprovider-mbody">
        <div className="djob-about">{p.about}</div>
        <div className="djob-h">{p.line}</div>
        {p.canChange && !editing && <div className="dprovider-macts">
          {p.configured ? <>
            <button type="button" className="dbtn small" id={`${p.id}-replace`} disabled={p.locked} onClick={() => setDraft("")}>Replace key</button>
            <button type="button" className="dbtn quiet small" id={`${p.id}-remove`} disabled={p.locked} onClick={() => void p.save(null)}>{p.busy ? "Removing…" : "Disconnect"}</button>
          </> : <button type="button" className="dbtn pri small" id={`${p.id}-add`} disabled={p.locked} onClick={() => setDraft("")}>Add key</button>}
        </div>}
        {edit}
      </div>}
      {p.footer}
    </div>;
  }

  return <div className="dprovider" role="group" aria-label={p.name}>
    <Logo logo={p.logo} />
    <div className="djob-text">
      <div className="djob-k">{p.name}</div>
      <div className="djob-about">{p.about}</div>
      <div className="djob-h">{p.line}</div>
    </div>
    {p.canChange && !editing && <div className="dprovider-actions">
      {p.configured ? <>
        <button type="button" className="dbtn quiet small" id={`${p.id}-replace`} disabled={p.locked} onClick={() => setDraft("")}>Replace</button>
        <button type="button" className="dbtn quiet small" id={`${p.id}-remove`} disabled={p.locked} onClick={() => void p.save(null)}>{p.busy ? "Removing…" : "Disconnect"}</button>
      </> : <button type="button" className="dbtn small" id={`${p.id}-add`} disabled={p.locked} onClick={() => setDraft("")}>Add key</button>}
    </div>}
    {edit}
    {p.footer}
  </div>;
}

/// How to get a key, step by step, with a button to the page that makes one.
function KeySteps({ guide }: { guide: KeyGuide }) {
  return <div className="dkey-steps">
    <ol>{guide.steps.map(step => <li key={step}>{step}</li>)}</ol>
    <button type="button" className="dbtn small" onClick={() => void invoke("open_url", { url: guide.url })}>{guide.open}</button>
  </div>;
}
