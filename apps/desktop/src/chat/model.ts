// Shared reactive state for the assistant's Settings > Models defaults, listed
// OpenRouter choices, and per-chat model overrides in the composer.

import { createStore } from "zustand";
import { changeListeners, S, type LinkState } from "../bar/core.ts";
import { invoke, listen } from "../ui/tauri.ts";
import type { ListedModel, OwnerModelChoices, OwnerModels } from "../settings/models-state.ts";
import { adoptModel, chooseModel, modelOverrideOf, parseModelPicks, type ModelPicks } from "./model-state.ts";
import { normalizeThinking, type ThinkingLevel } from "./thinking-state.ts";

const STORE_KEY = "chat.model";

export interface ChatModelsState {
  owner: OwnerModels | null;
  choices: ListedModel[] | null;
  decisionChoices: ListedModel[] | null;
  picks: ModelPicks;
  session: string | null;
}

export const chatModels = createStore<ChatModelsState>(() => ({
  owner: null,
  choices: null,
  decisionChoices: null,
  picks: stored(),
  session: S.session,
}));

changeListeners.push(now => chatModels.setState({ session: now.session }));

let loading = false;
let loaded = false;

/// Loads `owner_models` and `owner_model_choices` once when linked, so the composer
/// shows Settings' default model/thinking and lets the user switch models per turn.
export function ensureChatModelsLoaded() {
  if (S.link !== "linked" || loaded || loading) return;
  loading = true;
  void Promise.all([
    invoke<OwnerModels | null>("owner_models").catch(() => null),
    invoke<OwnerModelChoices | null>("owner_model_choices").catch(() => null),
  ]).then(([owner, listed]) => {
    loading = false;
    loaded = owner !== null || listed !== null;
    chatModels.setState(prev => ({
      owner: owner ?? prev.owner,
      choices: listed ? listed.models : prev.choices,
      decisionChoices: listed?.decision_models ?? prev.decisionChoices,
    }));
  });
}

/// Keeps the composer in sync whenever Settings > Models reads or saves changes.
export function syncOwnerModels(owner: OwnerModels | null) {
  if (owner !== null) loaded = true;
  chatModels.setState({ owner });
}

/// Keeps the composer's choices in sync whenever Settings > Models loads choices.
export function syncModelChoices(choices: ListedModel[] | null, decisionChoices: ListedModel[] | null) {
  chatModels.setState({ choices, decisionChoices });
}

/// Default thinking level from Settings > Models > Chat.
export function defaultChatThinking(owner: OwnerModels | null): ThinkingLevel {
  if (!owner) return normalizeThinking(null);
  const chat = owner.jobs.find(job => job.job === "chat")?.setting ?? owner.chat;
  return normalizeThinking(chat.thinking ?? chat.default_thinking);
}

/// Default model id from Settings > Models > Chat; null before `owner_models` loads.
export function defaultChatModel(owner: OwnerModels | null): string | null {
  if (!owner) return null;
  const chat = owner.jobs.find(job => job.job === "chat")?.setting ?? owner.chat;
  return chat.model;
}

/// The model override a message to `session` sends; null uses Settings > Models > Chat.
export function modelToSend(session: string | null, began: boolean): string | null {
  let now = stored();
  if (began && session !== null) save(now = adoptModel(now, session));
  chatModels.setState({ picks: now });
  const override = modelOverrideOf(now, session);
  const def = defaultChatModel(chatModels.getState().owner);
  return override !== null && override === def ? null : override;
}

/// Switches the model for the open chat (or new chat), persisting across turns.
export function setModelPick(model: string | null) {
  const def = defaultChatModel(chatModels.getState().owner);
  const now = chooseModel(stored(), S.session, model, def);
  save(now);
  chatModels.setState({ picks: now });
}

function stored(): ModelPicks {
  try { return parseModelPicks(localStorage.getItem(STORE_KEY)); } catch { return parseModelPicks(null); }
}

function save(now: ModelPicks) {
  try { localStorage.setItem(STORE_KEY, JSON.stringify(now)); } catch {}
}

// Re-fetch when the app links to a server.
listen<LinkState>("link-state", event => {
  if (event.payload === "linked") {
    loaded = false;
    ensureChatModelsLoaded();
  }
});
