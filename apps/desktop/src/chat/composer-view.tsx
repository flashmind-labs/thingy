// Shared chat prompt bar used by the main chat window, quick bar, and dashboard drawer.
import { Suspense, lazy, type KeyboardEvent, type ReactNode, type Ref } from "react";
import { AvatarFace } from "../ui/avatar.tsx";
import { ICON } from "../ui/icons.tsx";
import type { BotColor } from "../lists/bots-state.ts";

const ChatModelPicker = lazy(() => import("./model-view.tsx").then(({ ChatModelPicker }) => ({ default: ChatModelPicker })));
const ThinkingPicker = lazy(() => import("./thinking-view.tsx").then(({ ThinkingPicker }) => ({ default: ThinkingPicker })));

export interface ChatComposerProps {
  running: boolean;
  placeholder: string;
  ariaLabel?: string;
  botColor?: BotColor | null;
  bigAvatar?: boolean;
  hidden?: boolean;
  showThinking?: boolean;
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
  onSend(): void;
  onStop(): void;
  /** Optional extra controls placed beside the thinking picker (e.g. MicButton). */
  extra?: ReactNode;
  /** Optional trailing element inside the card (e.g. AskGrip). */
  trailing?: ReactNode;
}

export function ChatComposer({
  running,
  placeholder,
  ariaLabel,
  botColor = null,
  bigAvatar = false,
  hidden = false,
  showThinking = false,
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
  onSend,
  onStop,
  extra,
  trailing,
}: ChatComposerProps) {
  const controlled = value !== undefined;
  return (
    <div className={`dinput dgrow${hidden ? " lhid" : ""}`} data-busy={running ? "" : undefined}>
      <span className="drim" aria-hidden="true" />
      <AvatarFace mood={running ? "thinking" : "idle"} color={botColor} className={bigAvatar ? "big" : ""} />
      <textarea
        ref={textareaRef}
        id={textareaId}
        rows={1}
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
      {showThinking && <Suspense fallback={null}><ChatModelPicker /><ThinkingPicker /></Suspense>}
      {extra}
      {running ? (
        <button type="button" className="dbtn dstop" id={stopId} aria-label="Stop the reply" onClick={onStop}>
          <span className="dstopico" />
          Stop
        </button>
      ) : (
        <button
          type="button"
          className="dsend"
          id={sendId}
          aria-label="Send"
          title="Send"
          disabled={sendDisabled}
          onClick={onSend}
          dangerouslySetInnerHTML={{ __html: ICON.send }}
        />
      )}
      {trailing}
    </div>
  );
}
