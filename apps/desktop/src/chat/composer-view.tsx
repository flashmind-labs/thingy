import { Suspense, lazy } from "react";
import { ComposerInput, type ComposerInputProps } from "./composer-input.tsx";

const ChatModelPicker = lazy(() => import("./model-view.tsx").then(({ ChatModelPicker }) => ({ default: ChatModelPicker })));

export interface ChatComposerProps extends ComposerInputProps {
  showThinking?: boolean;
}

export function ChatComposer({ showThinking, extra, ...input }: ChatComposerProps) {
  return (
    <ComposerInput
      {...input}
      extra={<>{showThinking && <Suspense fallback={null}><ChatModelPicker /></Suspense>}{extra}</>}
    />
  );
}
