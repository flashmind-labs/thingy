import { useStore } from "zustand";
import { chatModels, defaultChatModel, defaultChatThinking, ensureChatModelsLoaded } from "./model.ts";
import { pickModel, pickThinking } from "./picks-sync.ts";
import { picks } from "./thinking.ts";
import { invoke } from "../ui/tauri.ts";
import { useEffect } from "react";
import { overrideOf } from "./thinking-state.ts";
import { ModelPicker, bare } from "./model-picker.tsx";

export function ChatModelPicker() {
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
