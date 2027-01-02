// What search finds in Settings: every row by the words on it and the words
// people use for it, with the page that holds it.
import { CLOUDFLARE_SUB, openSub, pageLabel, selectPage, type SettingsPage, type SettingsPath, type SettingsPlace } from "./settings-nav.ts";
import { MEDIA_KEY_META, MODEL_USES, SERVER_KEY_META } from "./models-state.ts";

/// What this app and its server have, which decides the pages Settings lists.
export interface SettingsHas {
  /// Signed in to an account.
  linked: boolean;
  /// The app knows its assistant's server.
  server: boolean;
  /// Live mode is on in this build.
  live: boolean;
  mobile: boolean;
  /// The computer is a Mac the assistant may use.
  mac: boolean;
  /// Pages an older server does not have.
  missing: ReadonlySet<SettingsPage>;
}

export interface SettingEntry extends SettingsPlace {
  id: string;
  title: string;
  /// Other words it is found by.
  words: readonly string[];
  /// What a row needs beyond its page.
  needs: "live" | "computer" | "linked" | null;
}

/// A row of `page`. `rows` are the labels it is found by on the page, best
/// first: a row that shows only sometimes names the one it sits under next.
function row(page: SettingsPage, title: string, words: readonly string[], rows: readonly string[] = [title], needs: SettingEntry["needs"] = null): SettingEntry {
  return { id: `${page}/${title}`, title, words, needs, path: selectPage(page), rows, start: null };
}

function page(id: SettingsPage, words: readonly string[]): SettingEntry {
  return row(id, pageLabel(id), words, []);
}

const JOBS = "What each job uses";

export const SETTINGS: readonly SettingEntry[] = [
  page("general", ["preferences"]),
  row("general", "Launch at login", ["autostart", "start at login", "open at startup"], undefined, "computer"),
  row("general", "Preview memories", ["recall", "draft"], undefined, "computer"),
  row("general", "Recall sensitivity", ["memories", "threshold", "rag", "suggestions"]),
  row("general", "Memory backend", ["honcho", "hindsight", "memory storage", "memory provider", "memories"], undefined, "linked"),
  row("general", "Import and export memories", ["export memories", "import memories", "migrate memories", "backup memories"], undefined, "linked"),
  row("general", "Show the assistant on screen", ["avatar", "robot", "mascot"], undefined, "computer"),

  page("computer", ["this mac", "mac access", "permissions"]),
  row("computer", "Run commands and use files", ["shell", "terminal"]),
  row("computer", "See and control the screen", ["screenshot", "mouse", "keyboard", "screen control"]),
  row("computer", "Work in the background", ["pointer"], ["Work in the background", "See and control the screen"]),
  row("computer", "Bring apps forward when needed", ["front window"], ["Bring apps forward when needed", "Work in the background", "See and control the screen"]),
  row("computer", "Privacy shield", ["mask passwords"], ["Privacy shield", "See and control the screen"]),
  row("computer", "Blocked apps", ["block an app", "hide app"], ["Block an app", "Privacy shield", "See and control the screen"]),

  page("voice", ["speech", "microphone", "audio"]),
  row("voice", "Voice input", ["speech to text", "transcription", "dictation", "voice input model"]),
  row("voice", "Spoken voice", ["text to speech", "voice model", "speaker"]),
  row("voice", "Speaking language", ["languages", "speech language"]),
  row("voice", "When I stop talking", ["send on pause"], undefined, "live"),
  row("voice", "Pause before sending", ["silence"], ["Pause before sending", "When I stop talking"], "live"),
  row("voice", "Speak replies", ["read replies aloud"], undefined, "live"),
  row("voice", "Voice sounds", ["sound effects", "mute"], undefined, "live"),
  row("voice", "Voice notes", ["notifications", "read aloud"]),

  page("appearance", ["look", "display"]),
  row("appearance", "Theme", ["dark mode", "light mode", "system theme"]),
  row("appearance", "Light theme", ["colors", "skin"]),
  row("appearance", "Dark theme", ["colors", "skin"]),
  row("appearance", "How much to show", ["detail", "simple", "everything"]),

  page("models", ["ai models", "llm"]),
  row("models", "ChatGPT plan", ["openai account", "codex", "subscription"], ["ChatGPT plan", "Model providers"]),
  row("models", "OpenRouter", ["provider"], ["OpenRouter", "Model providers"]),
  row("models", "Mistral", ["provider"], ["Mistral", "Model providers"]),
  row("models", "Venice", ["provider", "private models"], ["Venice", "Model providers"]),
  row("models", "Z.ai", ["provider", "glm"], ["Z.ai", "Model providers"]),
  row("models", "xAI", ["provider", "grok"], ["xAI", "Model providers"]),
  row("models", "Allow OpenRouter for chat", ["use openrouter for chat"], ["Allow for chat", "OpenRouter"]),
  row("models", "Your own Firecrawl key", ["your own keys", "add your own API key"], ["Your own keys", "Firecrawl"]),
  ...MODEL_USES.map(job => row("models", `${job.title} model`, [`model for ${job.title}`, ...job.about ? [job.about] : []], [job.title, JOBS])),
  row("models", "Memory search", ["embedding model"], ["Memory search", JOBS]),
  row("models", "Auto-compact", ["compaction", "context window", "summarize long chats"]),
  row("models", "Zero data retention", ["zdr", "privacy"], ["Zero data retention", JOBS]),
  row("models", "Block data collection", ["training", "privacy"], ["Block data collection", JOBS]),
  row("models", "Hosts per model", ["routing", "providers"], ["Hosts per model", JOBS]),

  row("instructions", "Instructions", ["custom instructions", "system prompt", "personality"], ["Your instructions"]),

  row("apps", "Composio", ["add Composio API key", "integrations"]),
  row("apps", "Kitesurf", ["cdp", "browser", "devtools", "integrations"], ["Use Kitesurf CDP", "Kitesurf"]),
  row("apps", "Rayfish", ["private networks", "integrations"]),
  row("apps", "Tailscale", ["tailnet", "private networks", "integrations"]),
  { ...row("apps", "Cloudflare", ["public address", "domain", "integrations"], []), path: openSub(CLOUDFLARE_SUB) },

  page("secrets", ["credentials", "tokens", "passwords", "environment variables"]),
  page("webhooks", ["events", "inbound"]),
  row("webhooks", "Public URL", ["server address", "share links"]),
  page("listeners", ["event listeners", "streams", "websocket", "mqtt", "tractive", "events"]),

  page("usage", ["cost", "spending"]),
  row("usage", "Tokens by agent", ["cost", "spending", "model", "provider", "chart"]),
  row("usage", "Activity, last 7 days", ["log", "background agents"]),

  page("people", ["members", "users", "family", "invite", "share"]),

  page("devices", ["account", "server"]),
  row("devices", "Your assistant", ["server address", "change server"]),
  row("devices", "This app's key", ["identity"]),
  row("devices", "Devices", ["phones", "computers", "remove device"]),
  ...[...SERVER_KEY_META, ...MEDIA_KEY_META].map(key => row("devices", `${key.name} API key`, [key.about, `add ${key.name} API key`, "service api keys", "shared api keys"], [key.name, "Shared API keys"])),
  row("devices", "Sign out", ["log out", "sign in", "log in"], ["Sign out…", "Sign in"]),
  row("devices", "Unlink this computer", ["unlink this mac", "disconnect"], ["Unlink this computer", "Devices"]),
];

function hasPage(id: SettingsPage, has: SettingsHas): boolean {
  if (has.missing.has(id)) return false;

  switch (id) {
    case "general": case "appearance": return true;
    case "computer": return has.server && has.mac;
    case "voice": case "devices": return has.server;
    case "models": case "instructions": case "apps": case "secrets": case "webhooks": case "listeners": case "usage": case "people": return has.linked;
  }
}

/// The settings this app shows.
export function settingsFound(has: SettingsHas): SettingEntry[] {
  return SETTINGS.filter(entry => hasPage(entry.path.page, has)
    && (entry.needs !== "live" || has.live)
    && (entry.needs !== "computer" || !has.mobile)
    && (entry.needs !== "linked" || has.linked));
}

/// A named row of `path`, such as one secret.
export function placeOf(path: SettingsPath, rows: readonly string[]): SettingsPlace {
  return { path, rows, start: null };
}
