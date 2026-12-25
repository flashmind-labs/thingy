import { focusAsk } from "./chat.ts";
import { editConsequence, PromptEditorView } from "./prompt-editor-view.tsx";
import { RETURN_SENDS } from "../ui/platform.ts";
import { resendEdited } from "./rerun.ts";
import { turnsFrom, type Turn } from "./transcript.ts";
import { turnState } from "./turn-state.ts";
import { askText } from "./turns.ts";

/// The prompt of `turn` as a field, in the place of its bubble.
export function PromptEditor({ turn, locked, close }: { turn: Turn; locked: boolean; close(): void }) {
  const gone = turnsFrom(turn);
  const acted = gone.some(from => turnState(from).steps.some(step => step.kind === "tool"));

  return <PromptEditorView sent={askText(turn)} note={editConsequence({ later: gone.length > 1, acted })} locked={locked} returnSends={RETURN_SENDS} send={text => resendEdited(turn, text)} close={close} cancel={() => { close(); focusAsk(); }} />;
}
