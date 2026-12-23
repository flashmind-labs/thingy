import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MessageCircle, Plus, Trash2 } from "lucide-react";
import { AvatarFace } from "../desktop/src/ui/avatar.tsx";
import {
  BOT_COLORS,
  BOT_TOOL_GROUPS,
  botDraftFrom,
  emptyBotDraft,
  normalizeBotColor,
  toggleItem,
  validateBotDraft,
  type Bot,
} from "../desktop/src/lists/bots-state.ts";
import type { ListedModel } from "../desktop/src/settings/models-state.ts";
import { Loaded, useRead, type Screen } from "./read";
import { ServiceIcon, type App, type Server } from "./service-icon";
import {
  Check,
  Confirm,
  Empty,
  Field,
  Group,
  Page,
  Pick,
  Row,
  Switch,
} from "./ui";

type Props = Screen & {
  bots: Bot[];
  models: ListedModel[];
  creating: boolean;
  change: (bots: Bot[]) => void;
  refresh: () => Promise<void>;
  start: (bot: Bot) => Promise<void>;
};

export function Bots(p: Props) {
  const [editing, edit] = useState<{ bot: Bot | null } | null>(
    p.creating ? { bot: null } : null,
  );
  const list = useRead(() => invoke<Bot[]>("bots"));
  useEffect(() => {
    if (list.data) p.change(list.data);
  }, [list.data]);
  if (editing)
    return <BotEditor {...p} bot={editing.bot} back={() => edit(null)} />;
  return (
    <Page
      title="Bots"
      back={p.back}
      busy={p.busy}
      action={
        p.bots.length > 0 && (
          <button aria-label="New bot" onClick={() => edit({ bot: null })}>
            <Plus size={24} />
          </button>
        )
      }
    >
      <Loaded from={list}>
        {() =>
          p.bots.length ? (
            <Group note="A bot is Thingy with a job of its own: its instructions, and the tools you let it use.">
              {p.bots.map((bot) => (
                <Row
                  key={bot.id}
                  title={bot.name}
                  detail={bot.enabled ? bot.description : "Off"}
                  icon={
                    <AvatarFace
                      mood="idle"
                      color={normalizeBotColor(bot.avatar_color)}
                      still
                    />
                  }
                  busy={p.busy}
                  open={() => edit({ bot })}
                  end={
                    bot.enabled && (
                      <button
                        className="row-end"
                        aria-label={"Chat with " + bot.name}
                        disabled={p.busy}
                        onClick={() => void p.run(() => p.start(bot))}
                      >
                        <MessageCircle size={20} />
                      </button>
                    )
                  }
                />
              ))}
            </Group>
          ) : (
            <Empty
              title="Create your first bot"
              icon={
                <div className="bot-trio">
                  {(["sky", "yellow", "mint"] as const).map((color) => (
                    <AvatarFace key={color} mood="idle" color={color} still />
                  ))}
                </div>
              }
            >
              <p>
                Give a bot a job, like planning trips or reviewing drafts. You
                choose its instructions and the tools it can use.
              </p>
              <button className="dbtn pri" onClick={() => edit({ bot: null })}>
                <Plus size={19} />
                New bot
              </button>
            </Empty>
          )
        }
      </Loaded>
    </Page>
  );
}

function BotEditor(p: Props & { bot: Bot | null }) {
  const [draft, set] = useState(() =>
    p.bot ? botDraftFrom(p.bot) : emptyBotDraft(),
  );
  const [error, fail] = useState("");
  const services = useRead(async () => {
    const [apps, servers] = await Promise.all([
      invoke<App[]>("apps"),
      invoke<Server[]>("mcps"),
    ]);
    return {
      apps: apps.filter((a) => a.connected),
      servers: servers.filter((s) => s.connected),
    };
  });
  function save() {
    const checked = validateBotDraft(draft);
    if (checked.kind === "error") {
      fail(checked.message);
      return;
    }
    fail("");
    const { kind, enabled, ...fields } = checked;
    void p.run(async () => {
      const saved = p.bot
        ? await invoke<Bot>("update_bot", {
            request: {
              id: p.bot.id,
              ...fields,
              enabled,
              clear_model: !fields.model,
            },
          })
        : await invoke<Bot>("create_bot", { request: fields });
      p.change([...p.bots.filter((b) => b.id !== saved.id), saved]);
      p.back();
    });
  }
  function remove(bot: Bot) {
    void p.run(async () => {
      await invoke("delete_bot", { request: { id: bot.id } });
      p.change(p.bots.filter((b) => b.id !== bot.id));
      p.back();
      await p.refresh();
    });
  }
  function tick(field: "builtin_tools" | "apps" | "mcp_servers", id: string) {
    return {
      on: draft[field].includes(id),
      change: () => set({ ...draft, [field]: toggleItem(draft[field], id) }),
    };
  }
  return (
    <Page
      title={p.bot ? "Edit bot" : "New bot"}
      back={p.back}
      busy={p.busy}
      footer={
        <>
          {error && (
            <p role="alert" className="derr">
              {error}
            </p>
          )}
          <button className="dbtn pri" disabled={p.busy} onClick={save}>
            Save bot
          </button>
        </>
      }
    >
      <Field label="Name">
        <input
          value={draft.name}
          onChange={(e) => set({ ...draft, name: e.target.value })}
        />
      </Field>
      <Field label="Description">
        <input
          value={draft.description}
          onChange={(e) => set({ ...draft, description: e.target.value })}
        />
      </Field>
      <Field label="Instructions">
        <textarea
          value={draft.instructions}
          onChange={(e) => set({ ...draft, instructions: e.target.value })}
        />
      </Field>
      <div className="bot-colors" role="group" aria-label="Color">
        {BOT_COLORS.map((c) => (
          <button
            key={c.id}
            aria-label={c.label}
            aria-pressed={draft.avatar_color === c.id}
            onClick={() => set({ ...draft, avatar_color: c.id })}
          >
            <AvatarFace mood="idle" color={c.id} still />
          </button>
        ))}
      </div>
      <Group>
        <Pick
          label="Model"
          value={draft.model}
          options={[
            ["", "Default"],
            ...p.models.map((m) => [m.id, m.name] as const),
          ]}
          change={(model) => set({ ...draft, model })}
        />
        {p.bot && (
          <Row
            title="Enabled"
            end={
              <Switch
                label="Enabled"
                on={draft.enabled}
                change={() => set({ ...draft, enabled: !draft.enabled })}
              />
            }
          />
        )}
      </Group>
      <Group label="Tools">
        {BOT_TOOL_GROUPS.map((t) => (
          <Check key={t.id} label={t.label} {...tick("builtin_tools", t.id)} />
        ))}
      </Group>
      {services.data &&
        services.data.apps.length + services.data.servers.length > 0 && (
          <Group label="Apps and servers">
            {services.data.apps.map((a) => (
              <Check
                key={a.slug}
                label={a.name}
                icon={<ServiceIcon item={a} />}
                {...tick("apps", a.slug)}
              />
            ))}
            {services.data.servers.map((s) => (
              <Check
                key={s.id}
                label={s.name}
                icon={<ServiceIcon item={s} />}
                {...tick("mcp_servers", s.id)}
              />
            ))}
          </Group>
        )}
      {p.bot && (
        <Group>
          <Confirm
            label="Delete bot"
            text="Its chats stay, and go on with Thingy."
            icon={<Trash2 size={20} />}
            danger
            busy={p.busy}
            confirm={() => p.bot && remove(p.bot)}
          />
        </Group>
      )}
    </Page>
  );
}
