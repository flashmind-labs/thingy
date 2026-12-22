import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { pushLayer } from "../ui/escape.ts";

/// Why an open editor cannot send.
export const EDIT_LOCKED = "Wait for the reply to end, or stop it, to send this.";

/// What sending an edited prompt removes, and what it cannot undo.
export function editConsequence(gone: { later: boolean; acted: boolean }) {
  const removed = gone.later ? "Sending removes this reply and every later message." : "Sending removes this reply.";
  return gone.acted ? `${removed} Actions Thingy already took are not undone.` : removed;
}

interface Props {
  /// The prompt as it was sent.
  sent: string;
  note: string;
  /// A reply runs or a card waits.
  locked: boolean;
  /// Whether Return sends, as on a computer; a phone's adds a line.
  returnSends: boolean;
  /// Sends the text in the prompt's place. Throws with the chat unchanged.
  send(text: string): Promise<void>;
  close(): void;
  cancel(): void;
}

/// A sent prompt as a field, in the place of its bubble. The desktop and the
/// phone share it. Nothing changes in the chat until it is sent.
export function PromptEditorView({ sent, note, locked, returnSends, send, close, cancel }: Props) {
  const field = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState(sent);
  const [state, setState] = useState<{ kind: "editing"; error: string | null } | { kind: "sending" }>({ kind: "editing", error: null });
  const sending = state.kind === "sending", ready = !locked && !sending && !!text.trim();

  const submit = async () => {
    if (!ready) return;
    setState({ kind: "sending" });

    try {
      await send(text.trim());
      close();
    } catch (error) {
      setState({ kind: "editing", error: error instanceof Error ? error.message : String(error) });
    }
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (!returnSends || event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    void submit();
  };

  useEffect(() => {
    const input = field.current;
    input?.focus();
    input?.setSelectionRange(input.value.length, input.value.length);
  }, []);
  // Once it is being sent, Escape has nothing left to cancel.
  const escape = useRef(() => {});
  escape.current = () => { if (!sending) cancel(); };
  useEffect(() => pushLayer(() => escape.current()), []);
  useLayoutEffect(() => {
    const input = field.current;
    if (!input) return;
    input.style.height = "auto";
    input.style.height = `${input.scrollHeight}px`;
  }, [text]);

  return <div className="dcoderen user dprompt-edit" role="group" aria-label="Edit message">
    {/* A pasted picture would otherwise land in the composer. */}
    <textarea ref={field} aria-label="Edited message" rows={1} value={text} disabled={sending} onChange={event => setText(event.target.value)} onKeyDown={onKeyDown} onPaste={event => event.stopPropagation()} />
    <div className="note">{locked && !sending ? EDIT_LOCKED : note}</div>
    {state.kind === "editing" && state.error !== null && <div className="derr" role="alert">{state.error}</div>}
    <div className="acts">
      <button type="button" className="dbtn quiet" disabled={sending} onClick={cancel}>Cancel</button>
      <button type="button" className="dbtn pri" disabled={!ready} onClick={() => void submit()}>{sending ? "Sending…" : "Send"}</button>
    </div>
  </div>;
}
