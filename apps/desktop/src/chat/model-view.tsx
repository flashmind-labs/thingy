import { useStore } from "zustand";
import { chatModels, defaultChatModel, defaultChatThinking, ensureChatModelsLoaded, setModelPick } from "./model.ts";
import { picks, setPick } from "./thinking.ts";
import { invoke } from "../ui/tauri.ts";
import { useEffect } from "react";
import { modelOverrideOf } from "./model-state.ts";
import { overrideOf } from "./thinking-state.ts";
import { ModelPicker, bare } from "./model-picker.tsx";

export function ChatModelPicker() {
  const state = useStore(chatModels);
  const levels = useStore(picks);
  useEffect(() => { ensureChatModelsLoaded(); }, []);
  const defaultId = defaultChatModel(state.owner);
  if (!state.owner || !defaultId) return null;
  return <ModelPicker all={state.choices ?? state.owner.suggested.map(bare)}
    defaultId={defaultId} modelOverride={modelOverrideOf(state.picks, state.session)}
    settingsThinking={defaultChatThinking(state.owner)} thinkingOverride={overrideOf(levels.picks, levels.session)}
    providerAuth={state.providerAuth} openUsage={url => void invoke("open_url", { url })}
    setModelPick={setModelPick} setPick={setPick} />;
}
