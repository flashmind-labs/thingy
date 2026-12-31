import { useStore } from "zustand";
import { chatModels, defaultChatModel, defaultChatThinking, ensureChatModelsLoaded, setMediaPick } from "./model.ts";
import { availableImageModels, availableVideoModels } from "./model-state.ts";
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
  const mediaPrices = useStore(chatModels, state => state.mediaPrices);
  const model = useStore(panelKind, state => state.imageModel);
  useEffect(() => { ensureChatModelsLoaded(); }, []);
  useEffect(() => {
    if (recent && !panelKind.getState().imageModel) panelKind.setState({ imageModel: recent });
  }, [recent]);
  return <ModelPicker images={images} mediaPrices={mediaPrices} modelOverride={model}
    setModelPick={imageModel => panelKind.setState({ imageModel })} />;
}

export function ChatModelPicker({ allowVideo = false }: { allowVideo?: boolean }) {
  const editing = useStore(panelKind, state => state.draft !== null);
  return editing ? <AttachmentModelPicker /> : <ConversationModelPicker allowVideo={allowVideo} />;
}

function ConversationModelPicker({ allowVideo }: { allowVideo: boolean }) {
  const state = useStore(chatModels);
  const levels = useStore(picks);
  useEffect(() => { ensureChatModelsLoaded(); }, []);
  const defaultId = defaultChatModel(state.owner);
  const serverKeys = allowVideo ? state.serverKeys : null;
  const imageModels = allowVideo ? availableImageModels(state.providerAuth, serverKeys) : [];
  const videoModels = allowVideo ? availableVideoModels(state.providerAuth, serverKeys) : [];
  const mediaPick = allowVideo ? state.mediaPick : null;
  const canMedia = allowVideo && (videoModels.length > 0 || imageModels.length > 0 || mediaPick !== null);
  if ((!state.owner || !defaultId) && !canMedia) return null;
  return <ModelPicker all={state.choices ?? (state.owner ? state.owner.suggested.map(bare) : [])}
    defaultId={defaultId ?? ""} modelOverride={overrideOf(state.picks, state.session)}
    settingsThinking={defaultChatThinking(state.owner)} thinkingOverride={overrideOf(levels.picks, levels.session)}
    providerAuth={state.providerAuth} serverKeys={serverKeys}
    imageModels={imageModels} videoModels={videoModels} mediaPrices={state.mediaPrices}
    mediaPick={mediaPick} setMediaPick={allowVideo ? setMediaPick : undefined}
    openUsage={url => void invoke("open_url", { url })}
    setModelPick={pickModel} setPick={pickThinking} />;
}
