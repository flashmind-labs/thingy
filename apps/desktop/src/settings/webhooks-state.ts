// Settings > Webhooks: typed domain models, validation, and state helpers.

export interface Webhook {
  id: string;
  name: string;
  url: string;
  custom_domain: string | null;
  has_secret: boolean;
  prompt: string | null;
  chat_id: string | null;
  bot_id?: string | null;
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

export interface CreateWebhookDraft {
  name: string;
  custom_domain: string;
  secret: string;
  generate_secret: boolean;
  prompt: string;
  bot_id?: string | null;
}

export interface EditWebhookDraft {
  name: string;
  custom_domain: string;
  secret: string;
  clear_secret: boolean;
  prompt: string;
  bot_id?: string | null;
}

export type WebhookField = "name" | "custom_domain" | "secret" | "prompt" | "public_url";

export interface WebhookError {
  field: WebhookField | "form";
  message: string;
}

export interface CreateWebhookRequest {
  name: string;
  custom_domain: string | null;
  secret: string | null;
  generate_secret: boolean;
  prompt: string | null;
  bot_id?: string | null;
}

export interface UpdateWebhookRequest {
  id: string;
  name: string | null;
  custom_domain: string | null;
  clear_custom_domain: boolean;
  secret: string | null;
  clear_secret: boolean;
  prompt: string | null;
  clear_prompt: boolean;
  bot_id?: string | null;
  clear_bot?: boolean;
  enabled: boolean | null;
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

export function checkCreate(draft: CreateWebhookDraft): Checked<CreateWebhookRequest> {
  const name = draft.name.trim();
  if (name === "") return { kind: "invalid", error: { field: "name", message: "Enter a name." } };
  if (name.length > MAX_NAME_LEN) {
    return { kind: "invalid", error: { field: "name", message: `Keep the name under ${MAX_NAME_LEN} characters.` } };
  }

  const domainErr = domainProblem(draft.custom_domain);
  if (domainErr !== null) return { kind: "invalid", error: { field: "custom_domain", message: domainErr } };

  const prompt = draft.prompt.trim();
  if (prompt.length > MAX_PROMPT_LEN) {
    return { kind: "invalid", error: { field: "prompt", message: `Keep instructions under ${MAX_PROMPT_LEN} characters.` } };
  }

  const secret = draft.secret.trim();
  return {
    kind: "send",
    request: {
      name,
      custom_domain: normalizeUrl(draft.custom_domain),
      secret: secret === "" ? null : secret,
      generate_secret: secret === "" && draft.generate_secret,
      prompt: prompt === "" ? null : prompt,
      bot_id: draft.bot_id ?? null,
    },
  };
}

export function checkEdit(webhook: Webhook, draft: EditWebhookDraft): Checked<UpdateWebhookRequest> {
  const name = draft.name.trim();
  if (name === "") return { kind: "invalid", error: { field: "name", message: "Enter a name." } };
  if (name.length > MAX_NAME_LEN) {
    return { kind: "invalid", error: { field: "name", message: `Keep the name under ${MAX_NAME_LEN} characters.` } };
  }

  const domainErr = domainProblem(draft.custom_domain);
  if (domainErr !== null) return { kind: "invalid", error: { field: "custom_domain", message: domainErr } };

  const prompt = draft.prompt.trim();
  if (prompt.length > MAX_PROMPT_LEN) {
    return { kind: "invalid", error: { field: "prompt", message: `Keep instructions under ${MAX_PROMPT_LEN} characters.` } };
  }

  const nextDomain = normalizeUrl(draft.custom_domain);
  const nextPrompt = prompt === "" ? null : prompt;
  const nextSecret = draft.secret.trim();
  const prevBot = webhook.bot_id ?? null;
  const nextBot = draft.bot_id !== undefined ? draft.bot_id : prevBot;

  const nameChanged = name !== webhook.name;
  const domainChanged = nextDomain !== webhook.custom_domain;
  const promptChanged = nextPrompt !== webhook.prompt;
  const secretChanged = draft.clear_secret || nextSecret !== "";
  const botChanged = nextBot !== prevBot;

  if (!nameChanged && !domainChanged && !promptChanged && !secretChanged && !botChanged) {
    return { kind: "unchanged" };
  }

  return {
    kind: "send",
    request: {
      id: webhook.id,
      name: nameChanged ? name : null,
      custom_domain: domainChanged && nextDomain !== null ? nextDomain : null,
      clear_custom_domain: domainChanged && nextDomain === null,
      secret: !draft.clear_secret && nextSecret !== "" ? nextSecret : null,
      clear_secret: draft.clear_secret,
      prompt: promptChanged && nextPrompt !== null ? nextPrompt : null,
      clear_prompt: promptChanged && nextPrompt === null,
      bot_id: botChanged && nextBot !== null ? nextBot : null,
      clear_bot: botChanged && nextBot === null,
      enabled: null,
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
