// Settings > Webhooks: typed domain models, validation, and state helpers.

export interface Webhook {
  id: string;
  name: string;
  url: string;
  custom_domain: string | null;
  has_secret: boolean;
  prompt: string | null;
  chat_id: string | null;
  bot_id: string | null;
  post: "new_chat" | "same_chat" | "unknown" | null;
  enabled: boolean;
  last_triggered_at: number | null;
  created_at: number;
  updated_at: number;
}

export interface WebhooksState {
  public_url: string | null;
  http_listen: string | null;
  webhooks: Webhook[];
}

export interface CreatedWebhook {
  webhook: Webhook;
  generated_secret: string | null;
}

/// What came of a call; `unknown` is one this app has no words for.
export type CallOutcome = "accepted" | "bad_signature" | "off" | "failed" | "unknown";

export interface WebhookCall {
  id: number;
  at: number;
  address: string | null;
  agent: string | null;
  event: string | null;
  outcome: CallOutcome;
  payload: string | null;
}

/// A page of a webhook's log, newest first.
export interface WebhookCalls {
  calls: WebhookCall[];
  more: boolean;
}

/// A webhook's log as its row shows it; `unsupported` on servers from before the log.
export type CallLog = { kind: "loading" } | { kind: "unsupported" } | { kind: "failed"; message: string } | { kind: "shown"; calls: readonly WebhookCall[]; more: boolean };

/// The log with the page that followed what it showed.
export function withPage(log: CallLog, page: WebhookCalls | null): CallLog {
  if (page === null) return { kind: "unsupported" };
  const shown = log.kind === "shown" ? log.calls : [];
  return { kind: "shown", calls: [...shown, ...page.calls], more: page.more };
}

export function outcomeText(outcome: CallOutcome): string {
  switch (outcome) {
    case "accepted": return "Accepted";
    case "bad_signature": return "Refused: wrong signature";
    case "off": return "Refused: webhook off";
    case "failed": return "Thingy could not start";
    case "unknown": return "Unknown result";
  }
}

/// What a form does with the signing secret: `keep` leaves an added webhook's as it is.
export type Signing = { kind: "generate" } | { kind: "own"; secret: string } | { kind: "none" } | { kind: "keep" };

/// What a webhook does with a call: Thingy reads it, or it is posted to a chat with no model.
/// `chat` of `same_chat` is null for a new empty one.
export type Delivery = { kind: "agent" } | { kind: "new_chat" } | { kind: "same_chat"; chat: string | null };

export function deliveryOf(webhook: Webhook): Delivery {
  switch (webhook.post) {
    case "same_chat": return { kind: "same_chat", chat: webhook.chat_id };
    case "new_chat":
    case "unknown": return { kind: "new_chat" };
    case null: return { kind: "agent" };
  }
}

const chatOf = (delivery: Delivery) => delivery.kind === "same_chat" ? delivery.chat : null;

/// The add and edit forms as typed.
export interface WebhookDraft {
  name: string;
  custom_domain: string;
  signing: Signing;
  prompt: string;
  bot_id: string | null;
  delivery: Delivery;
}

export type WebhookField = "name" | "custom_domain" | "secret" | "prompt" | "public_url";

export interface WebhookError {
  field: WebhookField | "form";
  message: string;
}

/// What `create_webhook` takes. Tauri reads a command's arguments in camel case.
export interface CreateWebhookRequest {
  name: string;
  customDomain: string | null;
  secret: string | null;
  generateSecret: boolean;
  prompt: string | null;
  botId: string | null;
  post: "new_chat" | "same_chat" | null;
  chatId: string | null;
}

/// What `update_webhook` takes; null keeps that part, and a `clear` flag removes it.
export interface UpdateWebhookRequest {
  id: string;
  name: string | null;
  customDomain: string | null;
  clearCustomDomain: boolean;
  secret: string | null;
  clearSecret: boolean;
  prompt: string | null;
  clearPrompt: boolean;
  botId: string | null;
  clearBot: boolean;
  enabled: boolean | null;
  /// Null keeps how calls are delivered.
  post: "new_chat" | "same_chat" | null;
  chatId: string | null;
  clearPost: boolean;
}

export type Checked<T> =
  | { kind: "send"; request: T }
  | { kind: "unchanged" }
  | { kind: "invalid"; error: WebhookError };

const MAX_NAME_LEN = 120;
const MAX_PROMPT_LEN = 2000;

export function domainProblem(raw: string): string | null {
  const trimmed = raw.trim();
  if (trimmed === "") return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return "Use an http:// or https:// URL.";
    }
    if (!parsed.hostname) return "Include a hostname.";
    if (parsed.search || parsed.hash) return "Remove query strings and fragments.";
    return null;
  } catch {
    return "Enter a full http:// or https:// URL.";
  }
}

export function normalizeUrl(raw: string): string | null {
  const trimmed = raw.trim().replace(/\/+$/, "");
  return trimmed === "" ? null : trimmed;
}

export function checkPublicUrl(raw: string, current: string | null): Checked<string | null> {
  const problem = domainProblem(raw);
  if (problem !== null) return { kind: "invalid", error: { field: "public_url", message: problem } };
  const next = normalizeUrl(raw);
  if (next === current) return { kind: "unchanged" };
  return { kind: "send", request: next };
}

/// The first mistake in a form, or null.
function draftProblem(draft: WebhookDraft): WebhookError | null {
  const name = draft.name.trim();
  if (name === "") return { field: "name", message: "Enter a name." };
  if (name.length > MAX_NAME_LEN) return { field: "name", message: `Keep the name under ${MAX_NAME_LEN} characters.` };

  const domain = domainProblem(draft.custom_domain);
  if (domain !== null) return { field: "custom_domain", message: domain };

  if (draft.signing.kind === "own" && draft.signing.secret.trim() === "") return { field: "secret", message: "Paste the secret, or pick another option." };
  if (draft.delivery.kind === "agent" && draft.prompt.trim().length > MAX_PROMPT_LEN) return { field: "prompt", message: `Keep instructions under ${MAX_PROMPT_LEN} characters.` };
  return null;
}

const ownSecret = (signing: Signing) => signing.kind === "own" ? signing.secret.trim() : null;

export function checkCreate(draft: WebhookDraft): Checked<CreateWebhookRequest> {
  const error = draftProblem(draft);
  if (error !== null) return { kind: "invalid", error };

  // A webhook that posts takes no instructions or bot, whatever was typed before.
  const agent = draft.delivery.kind === "agent";
  return {
    kind: "send",
    request: {
      name: draft.name.trim(),
      customDomain: normalizeUrl(draft.custom_domain),
      secret: ownSecret(draft.signing),
      generateSecret: draft.signing.kind === "generate",
      prompt: agent ? draft.prompt.trim() || null : null,
      botId: agent ? draft.bot_id : null,
      post: draft.delivery.kind === "agent" ? null : draft.delivery.kind,
      chatId: chatOf(draft.delivery),
    },
  };
}

/// An update of webhook `id` that changes nothing yet.
const noChange = (id: string): UpdateWebhookRequest => ({
  id, name: null, customDomain: null, clearCustomDomain: false, secret: null, clearSecret: false,
  prompt: null, clearPrompt: false, botId: null, clearBot: false, enabled: null, post: null, chatId: null, clearPost: false,
});

export function enabledRequest(webhook: Webhook, enabled: boolean): UpdateWebhookRequest {
  return { ...noChange(webhook.id), enabled };
}

export function checkEdit(webhook: Webhook, draft: WebhookDraft): Checked<UpdateWebhookRequest> {
  const error = draftProblem(draft);
  if (error !== null) return { kind: "invalid", error };

  const name = draft.name.trim(), domain = normalizeUrl(draft.custom_domain), prompt = draft.prompt.trim() || null;
  const agent = draft.delivery.kind === "agent";
  const before = deliveryOf(webhook);
  const deliveryChanged = draft.delivery.kind !== before.kind || chatOf(draft.delivery) !== chatOf(before);
  const domainChanged = domain !== webhook.custom_domain;
  const promptChanged = agent && prompt !== webhook.prompt;
  const botChanged = agent && draft.bot_id !== webhook.bot_id;
  const signingChanged = draft.signing.kind === "own" || draft.signing.kind === "none";
  if (name === webhook.name && !domainChanged && !promptChanged && !botChanged && !signingChanged && !deliveryChanged) return { kind: "unchanged" };

  return {
    kind: "send",
    request: {
      ...noChange(webhook.id),
      name: name === webhook.name ? null : name,
      customDomain: domainChanged ? domain : null,
      clearCustomDomain: domainChanged && domain === null,
      secret: ownSecret(draft.signing),
      clearSecret: draft.signing.kind === "none",
      prompt: promptChanged ? prompt : null,
      clearPrompt: promptChanged && prompt === null,
      botId: botChanged ? draft.bot_id : null,
      clearBot: botChanged && draft.bot_id === null,
      post: deliveryChanged && draft.delivery.kind !== "agent" ? draft.delivery.kind : null,
      chatId: deliveryChanged ? chatOf(draft.delivery) : null,
      clearPost: deliveryChanged && draft.delivery.kind === "agent",
    },
  };
}

export function withSavedWebhook(state: WebhooksState, saved: Webhook): WebhooksState {
  const exists = state.webhooks.some(item => item.id === saved.id);
  const webhooks = exists
    ? state.webhooks.map(item => (item.id === saved.id ? saved : item))
    : [saved, ...state.webhooks];
  return { ...state, webhooks };
}

export function withoutWebhook(state: WebhooksState, id: string): WebhooksState {
  return { ...state, webhooks: state.webhooks.filter(item => item.id !== id) };
}

export function withPublicUrl(state: WebhooksState, public_url: string | null): WebhooksState {
  const webhooks = state.webhooks.map(item => {
    if (item.custom_domain !== null) return item;
    const tokenIdx = item.url.indexOf("/webhooks/");
    if (tokenIdx < 0) return item;
    const path = item.url.slice(tokenIdx);
    return { ...item, url: public_url ? `${public_url}${path}` : path };
  });
  return { ...state, public_url, webhooks };
}

export function refusal(error: unknown): WebhookError {
  const text = error instanceof Error ? error.message : String(error);
  return { field: "form", message: text };
}
