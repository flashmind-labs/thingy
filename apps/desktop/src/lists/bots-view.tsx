import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import { AvatarFace, type Face } from "../ui/avatar.tsx";
import { Icon } from "../ui/icons.tsx";
import {
  BOT_COLORS,
  BOT_TOOL_GROUPS,
  normalizeBotColor,
  type Bot,
  type BotColor,
  type BotDraft,
} from "./bots-state.ts";
import type { Cron } from "./routines.ts";

export interface BotAppChoice {
  slug: string;
  name: string;
  connected: boolean;
}

export interface BotMcpChoice {
  id: string;
  name: string;
  ready: boolean;
}

export interface BotModelChoice {
  id: string;
  name: string;
}

export function BotAvatar({
  color,
  size = 24,
  mood = "idle",
  still = true,
}: {
  name?: string;
  color: string;
  size?: number;
  mood?: Face;
  still?: boolean;
}) {
  return (
    <span className="bot-av" style={{ width: `${size}px`, height: `${size}px` }}>
      <AvatarFace mood={mood} color={normalizeBotColor(color)} still={still} className="bot-face" />
    </span>
  );
}

export function BotsList(p: {
  list: Bot[];
  routines: Cron[];
  loaded: boolean;
  error: string;
  deletingId: string | null;
  hints: HintViewModel;
  onNew(): void;
  onChat(bot: Bot): void;
  onEdit(bot: Bot): void;
  onToggle(bot: Bot): void;
  onAskDelete(id: string | null): void;
  onDelete(bot: Bot): void;
}) {
  return (
    <>
      <div className="dhead">
        <span className="tt">
          <b>Bots</b>
          <small>Custom personas with scoped tools and wake routines</small>
        </span>
        <button type="button" className="dbtn pri" onClick={p.onNew}>
          <Icon name="add" />
          New bot
        </button>
      </div>

      {p.error && <div className="derr dpadx">{p.error}</div>}

      {p.loaded && p.list.length === 0 ? (
        <div className="dempty">
          <b className="dbig">No bots yet.</b>
          <span className="dmuted dblock">
            Create a specialized bot with its own persona, allowed apps or MCP servers, and routines that wake it.
          </span>
          <button type="button" className="dbtn pri" onClick={p.onNew}>New bot</button>
        </div>
      ) : (
        <div className="dlist top bot-list" role="list" aria-label="Bots">
          {p.list.map(bot => {
            const routineCount = p.routines.filter(r => r.bot_id === bot.id).length;
            const tags = [
              ...bot.apps,
              ...bot.mcp_servers.map(id => id.replace(/^mcp_/, "")),
              ...(routineCount > 0 ? [`${routineCount} ${routineCount === 1 ? "routine" : "routines"}`] : []),
            ];

            if (p.deletingId === bot.id) {
              return (
                <div key={bot.id} className="drt bot-item" role="listitem">
                  <BotAvatar name={bot.name} color={bot.avatar_color} size={28} />
                  <span className="tt">
                    <b>Delete {bot.name}?</b>
                    <span>Existing chats with this bot stay in your chat history.</span>
                  </span>
                  <span className="acts">
                    <button type="button" className="dbtn warn" onClick={() => p.onDelete(bot)}>Delete</button>
                    <button type="button" className="dbtn quiet" onClick={() => p.onAskDelete(null)}>Cancel</button>
                  </span>
                </div>
              );
            }

            return (
              <div key={bot.id} className={`drt bot-item${bot.enabled ? "" : " off"}`} role="listitem">
                <BotAvatar name={bot.name} color={bot.avatar_color} size={28} />
                <span className="tt">
                  <b>{bot.name}</b>
                  <span>{bot.description || "Custom bot"}</span>
                  <small>
                    {tags.length > 0 ? tags.join(" · ") : "No external tools selected"}
                    {bot.model ? ` · ${bot.model}` : ""}
                  </small>
                </span>
                <span className="acts">
                  <button type="button" className="dbtn" onClick={() => p.onChat(bot)}>Chat</button>
                  <button type="button" className="dbtn" onClick={() => p.onEdit(bot)}>Configure</button>
                  <button type="button" className="dbtn warn" onClick={() => p.onAskDelete(bot.id)}>Delete</button>
                  <button
                    type="button"
                    className="dswitch"
                    role="switch"
                    aria-checked={bot.enabled}
                    aria-label={`${bot.name} enabled`}
                    onClick={() => p.onToggle(bot)}
                  />
                </span>
              </div>
            );
          })}
        </div>
      )}

      <HintView value={p.hints} />
    </>
  );
}

export function BotEditor(p: {
  editing: Bot | null;
  draft: BotDraft;
  apps: BotAppChoice[];
  mcps: BotMcpChoice[];
  models: BotModelChoice[];
  routines: Cron[];
  busy: boolean;
  error: string;
  hints: HintViewModel;
  onChange(patch: Partial<BotDraft>): void;
  onToggleApp(slug: string): void;
  onToggleMcp(id: string): void;
  onToggleTool(id: string): void;
  onSave(): void;
  onCancel(): void;
  onAddRoutine(): void;
  onOpenRoutineChat(routine: Cron): void;
}) {
  const { draft, editing } = p;
  const connectedApps = p.apps.filter(a => a.connected || draft.apps.includes(a.slug));

  return (
    <>
      <div className="dhead">
        <span className="tt">
          <b>{editing ? `Configure ${editing.name}` : "New bot"}</b>
          <small>Define its persona, goal, and which tools it can use</small>
        </span>
      </div>

      <div className="dform dscroll bot-form">
        <label className="dfield">
          <span>Name</span>
          <input
            type="text"
            placeholder="Inbox Triage"
            value={draft.name}
            onChange={e => p.onChange({ name: e.currentTarget.value })}
          />
        </label>

        <label className="dfield">
          <span>Short goal</span>
          <input
            type="text"
            placeholder="Summarizes urgent mail each morning and tracks bugs"
            value={draft.description}
            onChange={e => p.onChange({ description: e.currentTarget.value })}
          />
        </label>

        <label className="dfield">
          <span>Persona &amp; instructions</span>
          <textarea
            rows={5}
            placeholder="Describe this bot's role, tone, workflow, and boundaries."
            value={draft.instructions}
            onChange={e => p.onChange({ instructions: e.currentTarget.value })}
          />
        </label>

        <div className="dfield">
          <span>Robot face color</span>
          <div className="dchips">
            {BOT_COLORS.map(color => (
              <button
                key={color.id}
                type="button"
                className="dchip bot-color-chip"
                aria-pressed={draft.avatar_color === color.id}
                onClick={() => p.onChange({ avatar_color: color.id as BotColor })}
              >
                <BotAvatar color={color.id} size={20} />
                {color.label}
              </button>
            ))}
          </div>
        </div>

        <label className="dfield">
          <span>Model override</span>
          <select
            value={draft.model}
            onChange={e => p.onChange({ model: e.currentTarget.value })}
          >
            <option value="">Default Thingy model</option>
            {p.models.map(m => (
              <option key={m.id} value={m.id}>{m.name}</option>
            ))}
          </select>
        </label>

        <div className="dfield">
          <span>Allowed connected apps</span>
          {connectedApps.length === 0 ? (
            <span className="dmuted">No connected apps yet. Connect apps in Apps to grant them here.</span>
          ) : (
            <div className="dchips">
              {connectedApps.map(app => (
                <button
                  key={app.slug}
                  type="button"
                  className="dchip"
                  aria-pressed={draft.apps.includes(app.slug)}
                  onClick={() => p.onToggleApp(app.slug)}
                >
                  {app.name}
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="dfield">
          <span>Allowed custom MCP servers</span>
          {p.mcps.length === 0 ? (
            <span className="dmuted">No custom MCP servers added yet.</span>
          ) : (
            <div className="dchips">
              {p.mcps.map(server => (
                <button
                  key={server.id}
                  type="button"
                  className="dchip"
                  aria-pressed={draft.mcp_servers.includes(server.id)}
                  onClick={() => p.onToggleMcp(server.id)}
                >
                  {server.name}
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="dfield">
          <span>Built-in tools</span>
          <div className="bot-tools-grid">
            {BOT_TOOL_GROUPS.map(tool => {
              const on = draft.builtin_tools.includes(tool.id);
              return (
                <button
                  key={tool.id}
                  type="button"
                  className={`bot-tool-opt${on ? " on" : ""}`}
                  aria-pressed={on}
                  onClick={() => p.onToggleTool(tool.id)}
                >
                  <b>{tool.label}</b>
                  <span>{tool.detail}</span>
                </button>
              );
            })}
          </div>
        </div>

        {editing && (
          <div className="dfield">
            <div className="bot-sec-row">
              <span>Routines waking this bot</span>
              <button type="button" className="dbtn small" onClick={p.onAddRoutine}>+ Add routine</button>
            </div>
            {p.routines.length === 0 ? (
              <span className="dmuted">No routines assigned to this bot yet.</span>
            ) : (
              <div className="bot-routines">
                {p.routines.map(r => (
                  <div key={r.id} className="bot-routine-row">
                    <span>
                      <b>{r.label || "Routine"}</b>
                      <small>{r.schedule}</small>
                    </span>
                    <button type="button" className="dbtn small" onClick={() => p.onOpenRoutineChat(r)}>
                      Open chat
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {p.error && <div className="derr">{p.error}</div>}

        <div className="dline">
          <button type="button" className="dbtn pri" disabled={p.busy} onClick={p.onSave}>
            {editing ? "Save" : "Create bot"}
          </button>
          <button type="button" className="dbtn quiet" onClick={p.onCancel}>Cancel</button>
        </div>
      </div>

      <HintView value={p.hints} />
    </>
  );
}
