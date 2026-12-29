// Shared chat prompt bar used by the main chat window, quick bar, and dashboard drawer.
import { type ClipboardEvent, type KeyboardEvent, type ReactNode, type Ref } from "react";
import { AvatarFace } from "../ui/avatar.tsx";
import { ICON } from "../ui/icons.tsx";
import type { BotColor } from "../lists/bots-state.ts";

export interface ComposerInputProps {
  running: boolean;
  placeholder: string;
  ariaLabel?: string;
  botColor?: BotColor | null;
  bigAvatar?: boolean;
  /** Whether the avatar shows in the box: not where it already shows beside the replies. */
  avatar?: boolean;
  hidden?: boolean;
  rows?: number;
  onPaste?: (event: ClipboardEvent<HTMLTextAreaElement>) => void;
  sendLabel?: string;
  /** Uncontrolled textarea ref (ChatShell manages value directly). */
  textareaRef?: Ref<HTMLTextAreaElement>;
  textareaId?: string;
  /** Controlled textarea props (DashboardView manages draft in React state). */
  value?: string;
  onChange?: (value: string) => void;
  onKeyDown?: (event: KeyboardEvent<HTMLTextAreaElement>) => void;
  onInput?: () => void;
  readOnly?: boolean;
  stopId?: string;
  sendId?: string;
  sendDisabled?: boolean;
  /** Whether Send stays beside Stop, for a prompt that also goes into a running reply. */
  sendsWhileRunning?: boolean;
  onSend(): void;
  onStop: (() => void) | null;
  /** Optional extra controls placed beside the thinking picker (e.g. MicButton). */
  extra?: ReactNode;
  /** What waits on the prompt, over its field. */
  top?: ReactNode;
  /** Optional trailing element inside the card (e.g. AskGrip). */
  trailing?: ReactNode;
}

export function ComposerInput({
  running,
  placeholder,
  ariaLabel,
  botColor = null,
  bigAvatar = false,
  avatar = true,
  hidden = false,
  rows = 1,
  onPaste,
  sendLabel = "Send",
  textareaRef,
  textareaId,
  value,
  onChange,
  onKeyDown,
  onInput,
  readOnly = false,
  stopId,
  sendId,
  sendDisabled = false,
  sendsWhileRunning = false,
  onSend,
  onStop,
  extra,
  top,
  trailing,
}: ComposerInputProps) {
  const stops = running && onStop !== null;
  const controlled = value !== undefined;
  return (
    <div className={`dinput dgrow${hidden ? " lhid" : ""}`} data-busy={running ? "" : undefined}>
      <span className="drim" aria-hidden="true" />
      {top}
      {avatar && <AvatarFace mood={running ? "thinking" : "idle"} color={botColor} className={bigAvatar ? "big" : ""} />}
      <textarea
        ref={textareaRef}
        id={textareaId}
        rows={rows}
        onPaste={onPaste}
        placeholder={placeholder}
        aria-label={ariaLabel}
        autoComplete="off"
        spellCheck={false}
        readOnly={readOnly}
        value={controlled ? value : undefined}
        onChange={controlled ? event => onChange?.(event.currentTarget.value) : undefined}
        onKeyDown={onKeyDown}
        onInput={onInput}
      />
      {extra}
      {stops && (
        <button type="button" className="dbtn dstop" id={stopId} aria-label="Stop the reply" onClick={onStop}>
          <span className="dstopico" />
          Stop
        </button>
      )}
      {(!stops || sendsWhileRunning) && (
        <button
          type="button"
          className="dsend"
          id={sendId}
          aria-label={sendLabel}
          title={sendLabel}
          disabled={sendDisabled}
          // The prompt keeps focus, so a phone's keyboard stays open.
          onMouseDown={event => event.preventDefault()}
          onClick={onSend}
          dangerouslySetInnerHTML={{ __html: ICON.send }}
        />
      )}
      {trailing}
    </div>
  );
}
