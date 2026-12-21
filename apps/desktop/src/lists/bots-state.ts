// Bots: typed domain models, validation, and sidebar grouping helpers.

export type BotColor = "sky" | "mint" | "pink" | "yellow" | "hot" | "link";

export type BotToolGroup =
  | "memory"
  | "web"
  | "files"
  | "shell"
  | "routines"
  | "webhooks"
  | "charts"
  | "screen";

export interface Bot {
  id: string;
  name: string;
  description: string;
  instructions: string;
  avatar_color: string;
  model: string | null;
  apps: string[];
  mcp_servers: string[];
  builtin_tools: string[];
  enabled: boolean;
  created_at: string;
  updated_at: string;
}

export interface BotColorOption {
  id: BotColor;
  label: string;
  swatch: string;
}

export const BOT_COLORS: readonly BotColorOption[] = [
  { id: "sky", label: "Sky", swatch: "#bfe0ff" },
  { id: "mint", label: "Mint", swatch: "#c7f9c6" },
  { id: "pink", label: "Pink", swatch: "#ff90e8" },
  { id: "yellow", label: "Yellow", swatch: "#ffc900" },
  { id: "hot", label: "Coral", swatch: "#ff958d" },
  { id: "link", label: "Lavender", swatch: "#cdb3ff" },
];

export interface BotToolOption {
  id: BotToolGroup;
  label: string;
  detail: string;
}

export const BOT_TOOL_GROUPS: readonly BotToolOption[] = [
  { id: "memory", label: "Memory", detail: "Share and search your Thingy memories" },
  { id: "web", label: "Web search & browse", detail: "Search the web and read pages" },
  { id: "files", label: "Files & images", detail: "Read, send, and generate files or images" },
  { id: "shell", label: "Shell commands", detail: "Run commands on the server or linked Mac" },
  { id: "routines", label: "Routines", detail: "Read or manage scheduled tasks and places" },
  { id: "webhooks", label: "Webhooks", detail: "Read or manage inbound webhooks" },
  { id: "charts", label: "Charts & cards", detail: "Render charts, product cards, and routes" },
  { id: "screen", label: "Mac screen", detail: "See and interact with the linked Mac screen" },
];

export const DEFAULT_BOT_TOOLS: readonly BotToolGroup[] = ["memory", "web"];

// Assistant tools whose success changes the saved bots.
const BOT_WRITE_TOOLS: ReadonlySet<string> = new Set(["create_bot", "update_bot", "delete_bot"]);

export function changesBots(tool: string, success: boolean): boolean {
  return success && BOT_WRITE_TOOLS.has(tool);
}

export interface BotDraft {
  name: string;
  description: string;
  instructions: string;
  avatar_color: BotColor;
  model: string;
  apps: string[];
  mcp_servers: string[];
  builtin_tools: string[];
  enabled: boolean;
}

export type CheckedBotDraft =
  | {
    kind: "ok";
    name: string;
    description: string;
    instructions: string;
    avatar_color: BotColor;
    model: string | null;
    apps: string[];
    mcp_servers: string[];
    builtin_tools: string[];
    enabled: boolean;
  }
  | { kind: "error"; field: "name" | "description" | "instructions"; message: string };

const MAX_NAME = 80;
const MAX_DESC = 300;
const MAX_INSTRUCTIONS = 8000;

export function normalizeBotColor(raw: string | null | undefined): BotColor {
  const found = BOT_COLORS.find(c => c.id === raw);
  return found ? found.id : "sky";
}

export function botColorSwatch(raw: string | null | undefined): string {
  const color = normalizeBotColor(raw);
  return BOT_COLORS.find(c => c.id === color)?.swatch ?? "#bfe0ff";
}

/// Two-letter badge initials for a bot's name.
export function botInitials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "B";
  if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
  return `${words[0][0]}${words[1][0]}`.toUpperCase();
}

export function emptyBotDraft(): BotDraft {
  return {
    name: "",
    description: "",
    instructions: "",
    avatar_color: "sky",
    model: "",
    apps: [],
    mcp_servers: [],
    builtin_tools: [...DEFAULT_BOT_TOOLS],
    enabled: true,
  };
}

export function botDraftFrom(bot: Bot): BotDraft {
  return {
    name: bot.name,
    description: bot.description,
    instructions: bot.instructions,
    avatar_color: normalizeBotColor(bot.avatar_color),
    model: bot.model ?? "",
    apps: [...bot.apps],
    mcp_servers: [...bot.mcp_servers],
    builtin_tools: [...bot.builtin_tools],
    enabled: bot.enabled,
  };
}

export function toggleItem(list: readonly string[], item: string): string[] {
  return list.includes(item) ? list.filter(x => x !== item) : [...list, item];
}

export function validateBotDraft(draft: BotDraft): CheckedBotDraft {
  const name = draft.name.trim();
  if (!name) return { kind: "error", field: "name", message: "Give the bot a name." };
  if (name.length > MAX_NAME) return { kind: "error", field: "name", message: `Name must be at most ${MAX_NAME} characters.` };

  const description = draft.description.trim();
  if (description.length > MAX_DESC) {
    return { kind: "error", field: "description", message: `Description must be at most ${MAX_DESC} characters.` };
  }

  const instructions = draft.instructions.trim();
  if (instructions.length > MAX_INSTRUCTIONS) {
    return { kind: "error", field: "instructions", message: `Instructions must be at most ${MAX_INSTRUCTIONS} characters.` };
  }

  const model = draft.model.trim() || null;
  return {
    kind: "ok",
    name,
    description,
    instructions,
    avatar_color: normalizeBotColor(draft.avatar_color),
    model,
    apps: [...new Set(draft.apps)],
    mcp_servers: [...new Set(draft.mcp_servers)],
    builtin_tools: [...new Set(draft.builtin_tools)],
    enabled: draft.enabled,
  };
}

/// Splits chats into regular Thingy chats and per-bot chat lists (preserving recency order).
export function splitChatsByBot<T extends { bot_id?: string | null; pinned: boolean }>(
  chats: readonly T[],
): { pinned: T[]; general: T[]; byBot: Map<string, T[]> } {
  const pinned: T[] = [];
  const general: T[] = [];
  const byBot = new Map<string, T[]>();

  for (const chat of chats) {
    if (chat.pinned) {
      pinned.push(chat);
      continue;
    }

    if (chat.bot_id) {
      const bucket = byBot.get(chat.bot_id);
      if (bucket) bucket.push(chat);
      else byBot.set(chat.bot_id, [chat]);
    } else {
      general.push(chat);
    }
  }

  return { pinned, general, byBot };
}
