// Bots list and editor pages.
import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { drawQueue, newChat, openRecent } from "../chat/chat.ts";
import { invoke } from "../ui/tauri.ts";
import {
  botDraftFrom,
  emptyBotDraft,
  toggleItem,
  validateBotDraft,
  type Bot,
  type BotDraft,
} from "./bots-state.ts";
import type { BotAppChoice, BotMcpChoice, BotModelChoice } from "./bots-view.tsx";
import { renderRoutineNew, type Cron } from "./routines.ts";

let botsCache: Bot[] = [];
const listeners: Array<() => void> = [];

export function cachedBots(): Bot[] {
  return botsCache;
}

export function findCachedBot(id: string | null | undefined): Bot | null {
  if (!id) return null;
  return botsCache.find(b => b.id === id) ?? null;
}

export function onBotsChanged(fn: () => void) {
  listeners.push(fn);
}

function notifyBotsChanged() {
  for (const fn of listeners) fn();
}

export async function loadBotsCache(): Promise<Bot[]> {
  try {
    botsCache = await invoke<Bot[]>("list_bots");
    if (S.view === "chat" && S.botId) drawQueue();
  } catch (e) {
    console.warn("loading bots:", e);
  }
  return botsCache;
}

let root: BarPageSlot | null = null;
function botPage() {
  return root ??= openBarPage(() => { root = null; });
}

interface EditorState {
  editing: Bot | null;
  draft: BotDraft;
  apps: BotAppChoice[];
  mcps: BotMcpChoice[];
  models: BotModelChoice[];
  routines: Cron[];
  busy: boolean;
  error: string;
}

let listError = "";
let listLoaded = false;
let listRoutines: Cron[] = [];
let deletingId: string | null = null;
let editor: EditorState | null = null;

export async function renderBots() {
  S.view = "bots";
  deletingId = null;
  listError = "";
  drawBotsList();

  try {
    const [bots, crons] = await Promise.all([
      loadBotsCache(),
      invoke<Cron[]>("list_crons").catch((): Cron[] => []),
    ]);
    botsCache = bots;
    listRoutines = crons;
    listLoaded = true;
    notifyBotsChanged();
  } catch (e) {
    listError = String(e);
    listLoaded = true;
  }

  if (S.view === "bots") drawBotsList();
}

function drawBotsList() {
  const page = botPage();
  flushSync(() => {
    page.show({
      view: "bots",
      props: {
        list: botsCache,
        routines: listRoutines,
        loaded: listLoaded,
        error: listError,
        deletingId,
        hints: hintModel([["esc", "back"]]),
        onNew: () => void renderBotEditor(null),
        onChat: (bot: Bot) => void startBotChat(bot.id),
        onEdit: (bot: Bot) => void renderBotEditor(bot),
        onToggle: (bot: Bot) => void toggleBot(bot),
        onAskDelete: (id: string | null) => { deletingId = id; drawBotsList(); },
        onDelete: (bot: Bot) => void removeBot(bot),
      },
    });
  });
}

async function toggleBot(bot: Bot) {
  try {
    const updated = await invoke<Bot>("update_bot", {
      id: bot.id,
      name: null,
      description: null,
      instructions: null,
      avatarColor: null,
      model: null,
      clearModel: false,
      apps: null,
      mcpServers: null,
      builtinTools: null,
      enabled: !bot.enabled,
    });
    botsCache = botsCache.map(b => b.id === updated.id ? updated : b);
    notifyBotsChanged();
    if (S.view === "bots") drawBotsList();
  } catch (e) {
    listError = String(e);
    if (S.view === "bots") drawBotsList();
  }
}

async function removeBot(bot: Bot) {
  try {
    await invoke("delete_bot", { id: bot.id });
    botsCache = botsCache.filter(b => b.id !== bot.id);
    deletingId = null;
    notifyBotsChanged();
    if (S.view === "bots") drawBotsList();
  } catch (e) {
    listError = String(e);
    deletingId = null;
    if (S.view === "bots") drawBotsList();
  }
}

export async function startBotChat(botId: string) {
  await newChat(botId);
}

export async function renderBotEditor(bot: Bot | null) {
  S.view = "bot-editor";
  editor = {
    editing: bot,
    draft: bot ? botDraftFrom(bot) : emptyBotDraft(),
    apps: [],
    mcps: [],
    models: [],
    routines: [],
    busy: false,
    error: "",
  };
  drawBotEditor();

  const [appsRes, mcpsRes, modelsRes, cronsRes] = await Promise.all([
    invoke<Array<{ slug: string; name: string; connected: boolean }>>("list_apps").catch(() => []),
    invoke<Array<{ id: string; name: string; ready?: boolean }>>("list_mcp_servers").catch(() => []),
    invoke<{ choices?: Array<{ id: string; name: string }> }>("owner_models").catch(() => ({ choices: [] })),
    bot ? invoke<Cron[]>("list_crons").catch((): Cron[] => []) : Promise.resolve<Cron[]>([]),
  ]);

  if (!editor || S.view !== "bot-editor") return;
  editor.apps = appsRes.map(a => ({ slug: a.slug, name: a.name, connected: a.connected }));
  editor.mcps = mcpsRes.map(m => ({ id: m.id, name: m.name, ready: m.ready ?? true }));
  editor.models = (modelsRes.choices ?? []).map(m => ({ id: m.id, name: m.name }));
  editor.routines = bot ? cronsRes.filter(c => c.bot_id === bot.id) : [];
  drawBotEditor();
}

function drawBotEditor() {
  if (!editor) return;
  const state = editor;
  const page = botPage();
  flushSync(() => {
    page.show({
      view: "bot-editor",
      props: {
        editing: state.editing,
        draft: state.draft,
        apps: state.apps,
        mcps: state.mcps,
        models: state.models,
        routines: state.routines,
        busy: state.busy,
        error: state.error,
        hints: hintModel([["esc", "cancel"]]),
        onChange: (patch: Partial<BotDraft>) => {
          state.draft = { ...state.draft, ...patch };
          state.error = "";
          drawBotEditor();
        },
        onToggleApp: (slug: string) => {
          state.draft = { ...state.draft, apps: toggleItem(state.draft.apps, slug) };
          drawBotEditor();
        },
        onToggleMcp: (id: string) => {
          state.draft = { ...state.draft, mcp_servers: toggleItem(state.draft.mcp_servers, id) };
          drawBotEditor();
        },
        onToggleTool: (id: string) => {
          state.draft = { ...state.draft, builtin_tools: toggleItem(state.draft.builtin_tools, id) };
          drawBotEditor();
        },
        onSave: () => void saveBot(),
        onCancel: () => void renderBots(),
        onAddRoutine: () => {
          if (state.editing) {
            renderRoutineNew(null, { botId: state.editing.id });
          }
        },
        onOpenRoutineChat: (r: Cron) => {
          void invoke<string>("open_cron_chat", { id: r.id }).then(session => openRecent(session));
        },
      },
    });
  });
}

async function saveBot() {
  if (!editor || editor.busy) return;
  const checked = validateBotDraft(editor.draft);
  if (checked.kind === "error") {
    editor.error = checked.message;
    drawBotEditor();
    return;
  }

  editor.busy = true;
  editor.error = "";
  drawBotEditor();

  try {
    if (editor.editing) {
      const updated = await invoke<Bot>("update_bot", {
        id: editor.editing.id,
        name: checked.name,
        description: checked.description,
        instructions: checked.instructions,
        avatarColor: checked.avatar_color,
        model: checked.model,
        clearModel: checked.model === null,
        apps: checked.apps,
        mcpServers: checked.mcp_servers,
        builtinTools: checked.builtin_tools,
        enabled: checked.enabled,
      });
      botsCache = botsCache.map(b => b.id === updated.id ? updated : b);
    } else {
      const created = await invoke<Bot>("create_bot", {
        name: checked.name,
        description: checked.description,
        instructions: checked.instructions,
        avatarColor: checked.avatar_color,
        model: checked.model,
        apps: checked.apps,
        mcpServers: checked.mcp_servers,
        builtinTools: checked.builtin_tools,
      });
      botsCache = [...botsCache, created].sort((a, b) => a.name.localeCompare(b.name));
    }

    notifyBotsChanged();
    await renderBots();
  } catch (e) {
    if (editor) {
      editor.busy = false;
      editor.error = String(e);
      drawBotEditor();
    }
  }
}
