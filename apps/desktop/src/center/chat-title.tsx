import { useLayoutEffect, useRef, useState } from "react";

type Draft = { kind: "closed" } | { kind: "editing"; value: string; saving: boolean; error: string | null };

const CLOSED: Draft = { kind: "closed" };

/// The open chat's title in the window's header, renamed with a double-click or Enter.
export function ChatTitle({ title, save }: { title: string; save(value: string): Promise<void> }) {
  const [draft, setDraft] = useState<Draft>(CLOSED);
  const input = useRef<HTMLInputElement>(null), label = useRef<HTMLSpanElement>(null);
  const busy = useRef(false), focusBack = useRef(false);
  const editing = draft.kind === "editing";

  useLayoutEffect(() => {
    if (editing) input.current?.select();
    else if (focusBack.current) { focusBack.current = false; label.current?.focus(); }
  }, [editing]);

  const close = (focus: boolean) => { focusBack.current = focus; setDraft(CLOSED); };
  const commit = async (focus: boolean) => {
    if (draft.kind !== "editing" || busy.current) return;
    const value = draft.value.trim();
    if (!value || value === title) { close(focus); return; }
    busy.current = true;
    setDraft({ ...draft, saving: true, error: null });
    try {
      await save(value);
      close(focus);
    } catch (failure) {
      setDraft({ ...draft, saving: false, error: `Could not save the title: ${String(failure)}` });
    } finally {
      busy.current = false;
    }
  };
  const begin = () => { if (!editing) setDraft({ kind: "editing", value: title, saving: false, error: null }); };

  if (draft.kind === "closed") {
    return <span ref={label} className="chat-title" tabIndex={0} role="button" aria-label={`Rename chat: ${title}`} title={`${title}\nDouble-click to rename`} onDoubleClick={begin} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); begin(); } }}>{title}</span>;
  }

  return <>
    <input ref={input} className="chat-title-input" data-keeps-escape="" value={draft.value} maxLength={200} aria-label="Chat title" aria-invalid={draft.error ? true : undefined} readOnly={draft.saving} autoFocus
      onChange={event => setDraft({ ...draft, value: event.currentTarget.value, error: null })}
      onBlur={() => { void commit(false); }}
      onKeyDown={event => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); void commit(true); }
        else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (!busy.current) close(true); }
      }} />
    {draft.error && <small className="derr" role="alert">{draft.error}</small>}
  </>;
}
