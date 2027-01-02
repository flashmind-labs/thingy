// Shared reactive state for the assistant's Settings > Models defaults, listed
// OpenRouter choices, and per-chat model overrides in the composer.

import { z } from "zod/v4";
import { createStore } from "zustand";
import { changeListeners, PANE, S, type LinkState } from "../bar/core.ts";
import { onShownChange } from "../ui/active.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { providerMediaAllowed, type ListedMediaModel, type ListedModel, type MediaModelPrice, type ModelProviderAuth, type OwnerModelChoices, type OwnerModels, type ProviderAuthStatus, type ServerKeysStatus } from "../settings/models-state.ts";
import { klingAvailable, mediaServiceKeyForId, type MediaPromptPick } from "./model-state.ts";
import { adopt, choose, normalizeThinking, overrideOf, picksOf, savePicks, storedPicks, type Picks, type ThinkingLevel } from "./thinking-state.ts";

const STORE_KEY = "chat.model";
const STORED = picksOf(z.string().min(1).max(200));

export interface ChatModelsState {
  owner: OwnerModels | null;
  choices: ListedModel[] | null;
  mediaPrices: readonly MediaModelPrice[];
  mediaModels: readonly ListedMediaModel[];
  providerAuth: ProviderAuthStatus | null;
  serverKeys: ServerKeysStatus | null;
  mediaPick: MediaPromptPick | null;
  picks: Picks<string>;
  session: string | null;
}

export const chatModels = createStore<ChatModelsState>(() => ({
  owner: null,
  choices: null,
  mediaPrices: [],
  mediaModels: [],
  providerAuth: null,
  serverKeys: null,
  mediaPick: null,
  picks: storedPicks(STORE_KEY, STORED),
  session: S.session,
}));

changeListeners.push(now => chatModels.setState(prev => ({
  session: now.session,
  mediaPick: now.session === prev.session ? prev.mediaPick : null,
})));

let loading = false;
let loaded = false;

/// Loads `owner_models`, `owner_model_choices`, `provider_auth` and `server_keys` once when linked,
/// so the composer shows Settings' default model/thinking and available media generators.
export function ensureChatModelsLoaded() {
  if (S.link !== "linked" || loaded || loading) return;
  loading = true;
  void Promise.all([
    invoke<OwnerModels | null>("owner_models").catch(() => null),
    invoke<OwnerModelChoices | null>("owner_model_choices").catch(() => null),
    invoke<ProviderAuthStatus | null>("provider_auth").catch(() => null),
    invoke<ServerKeysStatus | null>("server_keys").catch(() => null),
  ]).then(([owner, listed, providerAuth, serverKeys]) => {
    loading = false;
    loaded = owner !== null || listed !== null || providerAuth !== null || serverKeys !== null;
    chatModels.setState(prev => ({
      owner: owner ?? prev.owner,
      choices: listed ? listed.models : prev.choices,
      mediaPrices: listed ? (listed.media_prices ?? []) : prev.mediaPrices,
      mediaModels: listed ? (listed.media_models ?? []) : prev.mediaModels,
      providerAuth: providerAuth ?? prev.providerAuth,
      serverKeys: serverKeys ?? prev.serverKeys,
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
export function syncModelChoices(
  choices: ListedModel[] | null,
  mediaPrices: readonly MediaModelPrice[] | null = null,
  mediaModels: readonly ListedMediaModel[] | null = null,
) {
  chatModels.setState(prev => ({
    choices,
    mediaPrices: mediaPrices ?? prev.mediaPrices,
    mediaModels: mediaModels ?? prev.mediaModels,
  }));
}

function stillAllowed(
  pick: MediaPromptPick | null,
  providerAuth: ProviderAuthStatus | null,
  serverKeys: ServerKeysStatus | null,
): MediaPromptPick | null {
  if (!pick) return null;
  const serviceKey = mediaServiceKeyForId(pick.id);
  if (serviceKey === "grok") return providerAuth !== null && providerAuth.grok_connected !== true ? null : pick;
  if (serviceKey && !providerMediaAllowed(providerAuth, serviceKey, pick.kind)) return null;
  if (serviceKey === "kling") return serverKeys !== null && !klingAvailable(serverKeys) ? null : pick;
  const isMember = providerAuth?.can_change === false || serverKeys?.can_change === false;
  if (isMember) return null;
  if (serviceKey === "openrouter") {
    return providerAuth !== null && !providerAuth.openrouter_connected ? null : pick;
  }
  if (!serviceKey || serverKeys === null) return pick;
  return serverKeys.keys.some(entry => entry.service === serviceKey && entry.configured) ? pick : null;
}

/// Keeps provider auth state in sync between Settings > Models and the welcome screen.
export function syncProviderAuth(providerAuth: ProviderAuthStatus | null) {
  chatModels.setState(prev => ({
    providerAuth,
    mediaPick: stillAllowed(prev.mediaPick, providerAuth, prev.serverKeys),
  }));
}

/// Keeps server service keys in sync between Settings > Models and the composer.
export function syncServerKeys(serverKeys: ServerKeysStatus | null) {
  chatModels.setState(prev => ({
    serverKeys,
    mediaPick: stillAllowed(prev.mediaPick, prev.providerAuth, serverKeys),
  }));
}

/// Selects or clears an image or video generator for the current chat composer without changing the chat's LLM pick.
export function setMediaPick(mediaPick: MediaPromptPick | null) {
  chatModels.setState({ mediaPick });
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
  let now = storedPicks(STORE_KEY, STORED);
  if (began && session !== null) savePicks(STORE_KEY, now = adopt(now, session));
  chatModels.setState({ picks: now });
  const override = overrideOf(now, session);
  const def = defaultChatModel(chatModels.getState().owner);
  return override !== null && override === def ? null : override;
}

/// Switches the model for the open chat (or new chat), persisting across turns.
export function setModelPick(model: string | null) {
  const def = defaultChatModel(chatModels.getState().owner);
  const now = choose(storedPicks(STORE_KEY, STORED), S.session, model, def);
  savePicks(STORE_KEY, now);
  chatModels.setState({ picks: now });
}

/// The model picked for chat `session` on this device; null follows Settings.
export const modelPickOf = (session: string): string | null => overrideOf(storedPicks(STORE_KEY, STORED), session);

/// Takes what the server keeps for chat `session`.
export function putModelPick(session: string, model: string | null) {
  const now = choose(storedPicks(STORE_KEY, STORED), session, model, null);
  savePicks(STORE_KEY, now);
  chatModels.setState({ picks: now });
}

// The bar's page stays loaded while hidden, and the window may have changed Settings or this
// chat's model meanwhile.
if (!PANE) onShownChange(shown => {
  if (!shown) return;
  chatModels.setState({ picks: storedPicks(STORE_KEY, STORED) });
  refreshChatModels();
});

// Re-fetch when the app links to a server.
listen<LinkState>("link-state", event => {
  if (event.payload === "linked") {
    loaded = false;
    ensureChatModelsLoaded();
  }
});
