// Bots list page and compact configuration modal sheet.
import { createElement } from "react";
import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { drawQueue, newChat, openRecent } from "../chat/chat.ts";
import { closeMenu } from "../ui/menu.ts";
import { openSheet } from "../ui/parts.ts";
import { commandKey } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import {
  botDraftFrom,
  emptyBotDraft,
  toggleItem,
  validateBotDraft,
  type Bot,
  type BotDraft,
} from "./bots-state.ts";
import { BotSheetView, type BotAppChoice, type BotMcpChoice, type BotModelChoice } from "./bots-view.tsx";
import { renderRoutineEdit, renderRoutineNew, type Cron } from "./routines.ts";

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
    const bots = await invoke<Bot[] | null>("list_bots");
    botsCache = Array.isArray(bots) ? bots : [];
    if (S.view === "chat" && S.botId) drawQueue();
  } catch (e) {
    console.warn("loading bots:", e);
  }
  return botsCache;
}

// Reloads bots after the assistant changes them in chat, so the sidebar and
// an open Bots page show the change without reopening the page.
export async function refreshBots(): Promise<void> {
  await loadBotsCache();
  notifyBotsChanged();
  if (S.view === "bots" && listLoaded) drawBotsList();
}

let root: BarPageSlot | null = null;
function botPage() {
  return root ??= openBarPage(() => { root = null; });
}

let listError = "";
let listLoaded = false;
let listRoutines: Cron[] = [];
let deletingId: string | null = null;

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
        onNew: () => openBotSheet(null),
        onChat: (bot: Bot) => void newChat(bot.id),
        onEdit: (bot: Bot) => openBotSheet(bot),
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

export interface BotSheetOptions {
  onSaved?(bot: Bot): void;
}

/// Opens a compact modal sheet over the current window to create or configure a bot.
export function openBotSheet(bot: Bot | null, options: BotSheetOptions = {}) {
  closeMenu();

  const state: {
    editing: Bot | null;
    draft: BotDraft;
    apps: BotAppChoice[];
    mcps: BotMcpChoice[];
    models: BotModelChoice[];
    routines: Cron[];
    busy: boolean;
    error: string;
    open: boolean;
  } = {
    editing: bot,
    draft: bot ? botDraftFrom(bot) : emptyBotDraft(),
    apps: [],
    mcps: [],
    models: [],
    routines: [],
    busy: false,
    error: "",
    open: true,
  };

  let saveRef: () => void = () => {};
  const { close: shut, render } = openSheet(bot ? `Configure ${bot.name}` : "New bot", "am-sheet bot-sheet", {
    scrim: "bot-scrim",
    canClose: () => !state.busy,
    onClose: () => { state.open = false; },
    onKey: event => {
      if (commandKey(event) && event.key === "Enter") {
        event.preventDefault();
        saveRef();
        return true;
      }
      return false;
    },
  });

  const close = () => {
    if (!state.busy) shut();
  };

  const draw = () => {
    if (!state.open) return;
    render(createElement(BotSheetView, {
      editing: state.editing,
      draft: state.draft,
      apps: state.apps,
      mcps: state.mcps,
      models: state.models,
      routines: state.routines,
      busy: state.busy,
      error: state.error,
      onChange: (patch: Partial<BotDraft>) => {
        state.draft = { ...state.draft, ...patch };
        state.error = "";
        draw();
      },
      onToggleApp: (slug: string) => {
        state.draft = { ...state.draft, apps: toggleItem(state.draft.apps, slug) };
        draw();
      },
      onToggleMcp: (id: string) => {
        state.draft = { ...state.draft, mcp_servers: toggleItem(state.draft.mcp_servers, id) };
        draw();
      },
      onToggleTool: (id: string) => {
        state.draft = { ...state.draft, builtin_tools: toggleItem(state.draft.builtin_tools, id) };
        draw();
      },
      onSave: () => void save(),
      onCancel: close,
      onAddRoutine: () => {
        if (!state.editing) return;
        const botId = state.editing.id;
        shut();
        renderRoutineNew(null, { botId });
      },
      onEditRoutine: (routine: Cron) => {
        shut();
        renderRoutineEdit(routine);
      },
      onOpenRoutineChat: (r: Cron) => {
        shut();
        void invoke<string>("open_cron_chat", { id: r.id }).then(session => openRecent(session));
      },
    }));
  };

  const save = async () => {
    if (state.busy) return;
    const checked = validateBotDraft(state.draft);
    if (checked.kind === "error") {
      state.error = checked.message;
      draw();
      return;
    }

    state.busy = true;
    state.error = "";
    draw();

    try {
      let saved: Bot;
      if (state.editing) {
        saved = await invoke<Bot>("update_bot", {
          id: state.editing.id,
          memoryEdit: state.draft.memories === state.editing.memories ? null : {
            previous: state.editing.memories ?? {}, notes: state.draft.memories,
          },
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
        botsCache = botsCache.map(b => b.id === saved.id ? saved : b);
      } else {
        saved = await invoke<Bot>("create_bot", {
          name: checked.name,
          description: checked.description,
          instructions: checked.instructions,
          avatarColor: checked.avatar_color,
          model: checked.model,
          apps: checked.apps,
          mcpServers: checked.mcp_servers,
          builtinTools: checked.builtin_tools,
        });
        botsCache = [...botsCache, saved].sort((a, b) => a.name.localeCompare(b.name));
      }

      state.busy = false;
      notifyBotsChanged();
      if (S.view === "bots") drawBotsList();
      if (S.view === "chat" && S.botId === saved.id) drawQueue();
      shut();
      options.onSaved?.(saved);
    } catch (e) {
      state.busy = false;
      state.error = String(e);
      draw();
    }
  };

  saveRef = () => { void save(); };
  flushSync(() => draw());

  void Promise.all([
    invoke<Array<{ slug: string; name: string; connected: boolean }>>("list_apps").catch(() => []),
    invoke<Array<{ id: string; name: string; ready?: boolean }>>("list_mcp_servers").catch(() => []),
    invoke<{ choices?: Array<{ id: string; name: string }> }>("owner_models").catch(() => ({ choices: [] })),
    bot ? loadBotsCache() : Promise.resolve<Bot[]>([]),
    bot ? invoke<Cron[]>("list_crons").catch((): Cron[] => []) : Promise.resolve<Cron[]>([]),
  ]).then(([appsRes, mcpsRes, modelsRes, bots, cronsRes]) => {
    if (!state.open) return;
    const latest = bots.find(item => item.id === bot?.id);
    if (latest && state.draft.memories === bot?.memories) {
      state.editing = latest;
      state.draft.memories = latest.memories ?? {};
    }
    state.apps = appsRes.map(a => ({ slug: a.slug, name: a.name, connected: a.connected }));
    state.mcps = mcpsRes.map(m => ({ id: m.id, name: m.name }));
    state.models = (modelsRes.choices ?? []).map(m => ({ id: m.id, name: m.name }));
    state.routines = bot ? cronsRes.filter(c => c.bot_id === bot.id) : [];
    draw();
  });
}
