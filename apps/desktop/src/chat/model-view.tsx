import { useStore } from "zustand";
import { chatModels, defaultChatModel, defaultChatThinking, ensureChatModelsLoaded } from "./model.ts";
import { pickModel, pickThinking } from "./picks-sync.ts";
import { picks } from "./thinking.ts";
import { invoke } from "../ui/tauri.ts";
import { useEffect } from "react";
import { overrideOf } from "./thinking-state.ts";
import { ModelPicker, bare } from "./model-picker.tsx";
import { panelKind } from "./panel.ts";
import { useImageEditModels } from "./image-edit-view.tsx";

function AttachmentModelPicker() {
  const { models: images, recent } = useImageEditModels();
  const model = useStore(panelKind, state => state.imageModel);
  useEffect(() => {
    if (recent && !panelKind.getState().imageModel) panelKind.setState({ imageModel: recent });
  }, [recent]);
  return <ModelPicker images={images} modelOverride={model}
    setModelPick={imageModel => panelKind.setState({ imageModel })} />;
}

export function ChatModelPicker() {
  const editing = useStore(panelKind, state => state.draft !== null);
  return editing ? <AttachmentModelPicker /> : <ConversationModelPicker />;
}

function ConversationModelPicker() {
  const state = useStore(chatModels);
  const levels = useStore(picks);
  useEffect(() => { ensureChatModelsLoaded(); }, []);
  const defaultId = defaultChatModel(state.owner);
  if (!state.owner || !defaultId) return null;
  return <ModelPicker all={state.choices ?? state.owner.suggested.map(bare)}
    defaultId={defaultId} modelOverride={overrideOf(state.picks, state.session)}
    settingsThinking={defaultChatThinking(state.owner)} thinkingOverride={overrideOf(levels.picks, levels.session)}
    providerAuth={state.providerAuth} openUsage={url => void invoke("open_url", { url })}
    setModelPick={pickModel} setPick={pickThinking} />;
}
