import { Suspense, lazy, type ReactNode } from "react";
import { ComposerInput, type ComposerInputProps } from "./composer-input.tsx";

const ChatModelPicker = lazy(() => import("./model-view.tsx").then(({ ChatModelPicker }) => ({ default: ChatModelPicker })));

export interface ChatComposerProps extends ComposerInputProps {
  showThinking?: boolean;
  /** What comes before the thinking picker (e.g. AttachButton). */
  leading?: ReactNode;
}

export function ChatComposer({ showThinking, leading, extra, ...input }: ChatComposerProps) {
  return (
    <ComposerInput
      {...input}
      extra={<>{leading}{showThinking && <Suspense fallback={null}><ChatModelPicker /></Suspense>}{extra}</>}
    />
  );
}
