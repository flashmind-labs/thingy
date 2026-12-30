import { useLayoutEffect, useRef } from "react";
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
                  <BotAvatar color={bot.avatar_color} size={28} />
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
                <BotAvatar color={bot.avatar_color} size={28} />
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

const COMPACT_TOOL_LABELS: Record<string, string> = {
  web: "Web",
  files: "Files",
  shell: "Shell",
  routines: "Routines",
  webhooks: "Webhooks",
  charts: "Charts",
  screen: "Mac screen",
};

export function BotSheetView(p: {
  editing: Bot | null;
  draft: BotDraft;
  apps: BotAppChoice[];
  mcps: BotMcpChoice[];
  models: BotModelChoice[];
  routines: Cron[];
  busy: boolean;
  error: string;
  onChange(patch: Partial<BotDraft>): void;
  onToggleApp(slug: string): void;
  onToggleMcp(id: string): void;
  onToggleTool(id: string): void;
  onSave(): void;
  onCancel(): void;
  onAddRoutine(): void;
  onEditRoutine(routine: Cron): void;
  onOpenRoutineChat(routine: Cron): void;
}) {
  const { draft, editing } = p;
  const nameRef = useRef<HTMLInputElement>(null);
  const connectedApps = p.apps.filter(a => a.connected || draft.apps.includes(a.slug));
  const hasExternalTools = connectedApps.length > 0 || p.mcps.length > 0;

  useLayoutEffect(() => {
    nameRef.current?.focus();
  }, []);

  return (
    <form
      className="bot-sheet-form"
      onSubmit={event => {
        event.preventDefault();
        p.onSave();
      }}
    >
      <div className="am-head">
        <b>{editing ? editing.name : "New bot"}</b>
        <kbd>esc</kbd>
      </div>

      <div className="bot-id-row">
        <BotAvatar color={draft.avatar_color} size={44} still={false} />
        <div className="bot-id-main">
          <input
            ref={nameRef}
            className="ip-field"
            type="text"
            placeholder="Bot name"
            aria-label="Bot name"
            value={draft.name}
            disabled={p.busy}
            onChange={e => p.onChange({ name: e.currentTarget.value })}
          />
          <div className="bot-dots" role="radiogroup" aria-label="Robot color">
            {BOT_COLORS.map(color => (
              <button
                key={color.id}
                type="button"
                role="radio"
                className="bot-dot"
                aria-label={color.label}
                aria-checked={draft.avatar_color === color.id}
                title={color.label}
                style={{ background: color.swatch }}
                disabled={p.busy}
                onClick={() => p.onChange({ avatar_color: color.id as BotColor })}
              />
            ))}
          </div>
        </div>
      </div>

      <label className="bot-field">
        <span>Instructions</span>
        <textarea
          className="ip-field bot-textarea"
          rows={3}
          placeholder="What should this bot do, and how should it act?"
          value={draft.instructions}
          disabled={p.busy}
          onChange={e => p.onChange({ instructions: e.currentTarget.value })}
        />
      </label>

      {hasExternalTools && (
        <div className="bot-field">
          <span>Apps &amp; MCPs</span>
          <div className="dchips">
            {connectedApps.map(app => (
              <button
                key={`app:${app.slug}`}
                type="button"
                className="dchip"
                aria-pressed={draft.apps.includes(app.slug)}
                disabled={p.busy}
                onClick={() => p.onToggleApp(app.slug)}
              >
                {app.name}
              </button>
            ))}
            {p.mcps.map(server => (
              <button
                key={`mcp:${server.id}`}
                type="button"
                className="dchip"
                aria-pressed={draft.mcp_servers.includes(server.id)}
                disabled={p.busy}
                onClick={() => p.onToggleMcp(server.id)}
              >
                {server.name}
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="bot-field">
        <label>
          <input type="checkbox" checked={draft.builtin_tools.includes("memory")}
            disabled={p.busy} onChange={() => p.onToggleTool("memory")} />
          Read assistant memory
        </label>
        <small>This bot keeps private memories across chats. You can also let it read your assistant’s memories.</small>
      </div>

      {editing && <details className="bot-more">
        <summary>Private memories ({Object.keys(draft.memories).length})</summary>
        <div className="bot-more-body">
          {Object.keys(draft.memories).length === 0 && <small>Ask this bot to remember something in any of its chats.</small>}
          {Object.entries(draft.memories).map(([topic, note], index) => (
            <div className="bot-field" key={topic}>
              <div className="bot-sec-row">
                <label htmlFor={`bot-memory-${index}`}>{topic}</label>
                <button type="button" className="dbtn warn" disabled={p.busy} aria-label={`Delete memory ${topic}`} onClick={() => {
                  const memories = { ...draft.memories };
                  delete memories[topic];
                  p.onChange({ memories });
                }}>Delete</button>
              </div>
              <textarea id={`bot-memory-${index}`} className="ip-field bot-textarea" rows={2} maxLength={500}
                required disabled={p.busy} value={note}
                onChange={event => p.onChange({ memories: { ...draft.memories, [topic]: event.currentTarget.value } })} />
            </div>
          ))}
        </div>
      </details>}

      <details className="bot-more">
        <summary>More options</summary>
        <div className="bot-more-body">
          <div className="bot-field">
            <span>Built-in tools</span>
            <div className="dchips">
              {BOT_TOOL_GROUPS.map(tool => (
                <button
                  key={tool.id}
                  type="button"
                  className="dchip"
                  title={tool.detail}
                  aria-pressed={draft.builtin_tools.includes(tool.id)}
                  disabled={p.busy}
                  onClick={() => p.onToggleTool(tool.id)}
                >
                  {COMPACT_TOOL_LABELS[tool.id] ?? tool.label}
                </button>
              ))}
            </div>
          </div>

          <label className="bot-field">
            <span>Model</span>
            <select
              className="ip-field"
              value={draft.model}
              disabled={p.busy}
              onChange={e => p.onChange({ model: e.currentTarget.value })}
            >
              <option value="">Default Thingy model</option>
              {p.models.map(m => (
                <option key={m.id} value={m.id}>{m.name}</option>
              ))}
            </select>
          </label>

          <label className="bot-field">
            <span>Short note (optional)</span>
            <input
              className="ip-field"
              type="text"
              placeholder="Shown in the Bots list"
              value={draft.description}
              disabled={p.busy}
              onChange={e => p.onChange({ description: e.currentTarget.value })}
            />
          </label>

          {editing && (
            <div className="bot-field">
              <div className="bot-sec-row">
                <span>Routines</span>
                <button type="button" className="dbtn small" onClick={p.onAddRoutine}>+ Add routine</button>
              </div>
              {p.routines.length === 0 ? (
                <span className="dmuted">None assigned yet.</span>
              ) : (
                <div className="bot-routines">
                  {p.routines.map(r => (
                    <div key={r.id} className="bot-routine-row">
                      <span>
                        <b>{r.label || "Routine"}</b>
                        <small>{r.schedule}</small>
                      </span>
                      <button type="button" className="dbtn small" onClick={() => p.onEditRoutine(r)}>Edit</button>
                      <button type="button" className="dbtn small" onClick={() => p.onOpenRoutineChat(r)}>
                        Open chat
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      </details>

      {p.error && <div className="am-msg bad">{p.error}</div>}

      <div className="gp-foot">
        <button type="button" className="dbtn quiet" disabled={p.busy} onClick={p.onCancel}>Cancel</button>
        <button type="submit" className="dbtn pri" disabled={p.busy}>
          {editing ? "Save" : "Create"}
        </button>
      </div>
    </form>
  );
}
