// A job's thinking picker in Settings > Models: the composer's menu over the job's
// choices. Loaded on its own, as react-aria needs a DOM.

import { ThinkingMenu } from "../chat/thinking-view.tsx";
import { jobThinking, thinkingChoices, thinkingLabel, type JobThinking, type ListedModel, type ModelUse, type OwnerModels } from "./models-state.ts";

export function JobThinkingMenu(p: { use: ModelUse; models: OwnerModels; choices: ListedModel[] | null; locked: boolean; think(thinking: JobThinking): void }) {
  return <ThinkingMenu id={`thinking-${p.use}`} label={thinkingLabel(p.models, p.use)} pick={jobThinking(p.models, p.use)} plain="default"
    choices={thinkingChoices(p.models, p.use, p.choices)} locked={p.locked} placement="bottom end" choose={p.think} />;
}
