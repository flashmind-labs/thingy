import { useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Spinner } from "../ui/kit.tsx";
import { canSave, sizeLabel } from "./instructions-state.ts";

/// Settings > Instructions: the user's own rules, which the server adds to
/// the assistant's system prompt.
export function InstructionsView({ saved, update }: { saved: string; update: (saved: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const text = draft ?? saved;

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const kept = await invoke<string>("set_custom_instructions", { text });
      // Typing during the save stays as a draft.
      setDraft(now => now === text ? null : now);
      update(kept);
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  return <form className="dform dsecret-add dinstructions" aria-label="Instructions" onSubmit={e => { e.preventDefault(); void save(); }}>
    <p>Added to the system prompt of every chat and routine, bots included.</p>
    <textarea className="dmono" rows={16} aria-label="Your instructions" placeholder="Keep replies short. Call me Sam." spellCheck={false}
      value={text} onChange={e => setDraft(e.currentTarget.value)} />
    {error && <div className="derr" role="alert">{error}</div>}
    <div className="dsecret-footer">
      <small>{sizeLabel(text)}</small>
      {busy ? <span className="dmuted"><Spinner /> Saving…</span>
        : <button type="submit" className="dbtn pri" disabled={!canSave(text, saved)}>Save</button>}
    </div>
  </form>;
}
