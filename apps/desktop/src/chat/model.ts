// Shared reactive state for the assistant's Settings > Models defaults, listed
// OpenRouter choices, and per-chat model overrides in the composer.

import { createStore } from "zustand";
import { changeListeners, S, type LinkState } from "../bar/core.ts";
import { invoke, listen } from "../ui/tauri.ts";
import type { ListedModel, ModelProviderAuth, OwnerModelChoices, OwnerModels, ProviderAuthStatus } from "../settings/models-state.ts";
import { adoptModel, chooseModel, modelOverrideOf, parseModelPicks, type ModelPicks } from "./model-state.ts";
import { normalizeThinking, type ThinkingLevel } from "./thinking-state.ts";

const STORE_KEY = "chat.model";

export interface ChatModelsState {
  owner: OwnerModels | null;
  choices: ListedModel[] | null;
  decisionChoices: ListedModel[] | null;
  providerAuth: ProviderAuthStatus | null;
  picks: ModelPicks;
  session: string | null;
}

export const chatModels = createStore<ChatModelsState>(() => ({
  owner: null,
  choices: null,
  decisionChoices: null,
  providerAuth: null,
  picks: stored(),
  session: S.session,
}));

changeListeners.push(now => chatModels.setState({ session: now.session }));

let loading = false;
let loaded = false;

/// Loads `owner_models`, `owner_model_choices` and `provider_auth` once when linked, so
/// the composer shows Settings' default model/thinking and first-run setup when needed.
export function ensureChatModelsLoaded() {
  if (S.link !== "linked" || loaded || loading) return;
  loading = true;
  void Promise.all([
    invoke<OwnerModels | null>("owner_models").catch(() => null),
    invoke<OwnerModelChoices | null>("owner_model_choices").catch(() => null),
    invoke<ProviderAuthStatus | null>("provider_auth").catch(() => null),
  ]).then(([owner, listed, providerAuth]) => {
    loading = false;
    loaded = owner !== null || listed !== null || providerAuth !== null;
    chatModels.setState(prev => ({
      owner: owner ?? prev.owner,
      choices: listed ? listed.models : prev.choices,
      decisionChoices: listed?.decision_models ?? prev.decisionChoices,
      providerAuth: providerAuth ?? prev.providerAuth,
    }));
  });
}

/// Forces a fresh read of `owner_models`, `owner_model_choices` and `provider_auth`.
export function refreshChatModels() {
  loaded = false;
  loading = false;
  ensureChatModelsLoaded();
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

/// Keeps provider auth state in sync between Settings > Models and the welcome screen.
export function syncProviderAuth(providerAuth: ProviderAuthStatus | null) {
  chatModels.setState({ providerAuth });
}

/// Signs the server in to `provider` through the browser, which takes as long as the user does.
export async function connectProvider(provider: ModelProviderAuth) {
  const status = await invoke<ProviderAuthStatus>("connect_provider_auth", { provider }, 310_000);
  syncProviderAuth(status);
  refreshChatModels();
  window.dispatchEvent(new CustomEvent("thingy:credits-refresh"));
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
