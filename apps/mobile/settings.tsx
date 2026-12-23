import { Confirm, call } from "./workspace";
import { Service, AddService, MemoryActions } from "./management";
import fastmail from "./fastmail.svg";
import github from "../desktop/dist/github.svg";
import {
  siDiscord,
  siGmail,
  siGooglecalendar,
  siLinear,
  siNotion,
  siStripe,
  siTelegram,
  siUmbrel,
  type SimpleIcon,
} from "simple-icons";
import {
  Bot as BotIcon,
  Brain,
  CalendarClock,
  BookOpen,
  Blocks,
  Webhook,
  ChevronLeft,
  ChevronRight,
  Plus,
  Search,
  CheckCircle2,
  Pencil,
  MessageCircle,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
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
import type { Chat } from "./navigation";

export type Model = import("../desktop/src/settings/models-state.ts").ListedModel;
export type App = {
  kind: [0 | 1];
  configured: boolean;
  logo_url: string | null;
  name: string;
  slug: string;
  connected: boolean;
};
export type Server = {
  icon_url: string | null;
  transport: { kind: string; proxy: unknown } | null;
  name: string;
  id: string;
  connected: boolean;
};
const brands = new Map<string, SimpleIcon>(
  [
    siDiscord,
    siGmail,
    siGooglecalendar,
    siLinear,
    siNotion,
    siStripe,
    siTelegram,
    siUmbrel,
  ].map((icon) => [icon.slug, icon]),
);
const logos = new Map([
  ["fastmail", fastmail],
  ["github", github],
]);
const swatches = [
  "#5747a4",
  "#027965",
  "#2464a7",
  "#aa405e",
  "#a75512",
  "#634e90",
];
function ServiceIcon({ item }: { item: App | Server }) {
  const [failed, setFailed] = useState<string | null>(null);
  const slug = ("slug" in item ? item.slug : item.name)
    .toLowerCase()
    .replace(/[ _-]/g, "");
  const brand = brands.get(slug);
  const supplied =
    "slug" in item
      ? item.logo_url
      : item.transport?.proxy
        ? null
        : item.icon_url;
  const url =
    logos.get(slug) ?? (supplied?.startsWith("https://") ? supplied : null);
  if (brand)
    return (
      <span
        className="service-icon brand"
        data-service={slug}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" fill={"#" + brand.hex}>
          <path d={brand.path} />
        </svg>
      </span>
    );
  if (url && failed !== url)
    return (
      <span className="service-icon" data-service={slug} aria-hidden="true">
        <img
          src={url}
          alt=""
          referrerPolicy="no-referrer"
          onError={() => setFailed(url)}
        />
      </span>
    );
  const words = item.name.trim().split(/[ _-]+/u);
  const initials = words
    .slice(0, 2)
    .map((word) => Array.from(word)[0])
    .join("")
    .toUpperCase();
  const color = Array.from(slug).reduce(
    (n, c) => (n * 31 + c.charCodeAt(0)) % swatches.length,
    0,
  );
  return (
    <span
      aria-hidden="true"
      className="service-icon"
      style={{ backgroundColor: swatches[color] }}
    >
      {initials || "?"}
    </span>
  );
}
export type Routine = {
  chat_id: string | null;
  id: string;
  label: string;
  prompt: string;
  enabled: boolean;
  schedule: string;
  bot_id: string | null;
};
type Skill = {
  id: string;
  name: string;
  description: string;
  body: string;
  enabled: boolean;
};
type Memory = { id: string; category: string; content: string };
type Hook = {
  id: string;
  name: string;
  enabled: boolean;
  prompt: string | null;
  bot_id: string | null;
  chat_id: string | null;
  url: string;
  has_secret: boolean;
};
type Props = {
  bots: Bot[];
  models: Model[];
  busy: boolean;
  run: (action: () => Promise<void>) => Promise<void>;
  changeBots: (bots: Bot[]) => void;
  refresh: () => Promise<void>;
  open: (chat: Chat) => Promise<void>;
  start: (bot: Bot) => Promise<void>;
};
const tabs = [
  "Bots",
  "Memories",
  "Routines",
  "Skills",
  "Apps",
  "Webhooks",
] as const;
type Tab = (typeof tabs)[number];
const icons = {
  Bots: BotIcon,
  Memories: Brain,
  Routines: CalendarClock,
  Skills: BookOpen,
  Apps: Blocks,
  Webhooks: Webhook,
};
const labels = {
  Bots: "Bots",
  Memories: "Memory",
  Routines: "Routines",
  Skills: "Skills",
  Apps: "Apps",
  Webhooks: "Hooks",
};
const pageSize = 20;
export function Settings(
  p: Props & {
    routineId: string | null;
    initiallyCreating: boolean;
    exit: () => void;
  },
) {
  const createOnOpen = useRef(p.initiallyCreating);
  const [tab, select] = useState<Tab>(p.routineId ? "Routines" : "Bots");
  const [editor, edit] = useState<{ bot: Bot | null } | null>(null);
  const [apps, setApps] = useState<App[]>([]);
  const [servers, setServers] = useState<Server[]>([]);
  const [memories, setMemories] = useState<Memory[]>([]);
  const [routines, setRoutines] = useState<Routine[]>([]);
  const [skills, setSkills] = useState<Skill[]>([]);
  const [hooks, setHooks] = useState<Hook[]>([]);
  const [loading, setLoading] = useState(true);
  const [failure, fail] = useState("");
  const [revision, reload] = useState(0);
  const [query, search] = useState("");
  const [limit, setLimit] = useState(pageSize);
  const [memory, inspect] = useState<Memory | null>(null);
  const results = memories.filter((m) =>
    m.content.toLowerCase().includes(query.trim().toLowerCase()),
  );
  const content = useRef<HTMLElement>(null);
  useEffect(() => {
    let active = true;
    async function load() {
      switch (tab) {
        case "Bots": {
          const bots = await invoke<Bot[]>("bots");
          if (active) p.changeBots(bots);
          if (active && createOnOpen.current) {
            createOnOpen.current = false;
            showEditor(null);
          }
          break;
        }
        case "Apps": {
          const [a, s] = await Promise.all([
            invoke<App[]>("apps"),
            invoke<Server[]>("mcps"),
          ]);
          if (active) {
            setApps(a);
            setServers(s);
          }
          break;
        }
        case "Memories": {
          const data = await invoke<Memory[]>("memories");
          if (active) setMemories(data);
          break;
        }
        case "Routines": {
          const data = await invoke<Routine[]>("routines");
          if (active)
            setRoutines(
              [...data].sort(
                (a, b) =>
                  Number(b.id === p.routineId) - Number(a.id === p.routineId),
              ),
            );
          break;
        }
        case "Skills": {
          const data = await invoke<Skill[]>("skills");
          if (active) setSkills(data);
          break;
        }
        case "Webhooks": {
          const data = await invoke<{ webhooks: Hook[] }>("webhooks");
          if (active) setHooks(data.webhooks);
          break;
        }
      }
    }
    fail("");
    // Keep an expanded account panel mounted while its connections refresh.
    if (tab !== "Apps") setLoading(true);
    void load()
      .catch((e) => {
        if (active) fail(String(e));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [tab, revision]);
  function showEditor(bot: Bot | null) {
    void p.run(async () => {
      const [a, s] = await Promise.all([
        invoke<App[]>("apps"),
        invoke<Server[]>("mcps"),
      ]);
      setApps(a);
      setServers(s);
      edit({ bot });
    });
  }
  function mutate(action: () => Promise<unknown>) {
    void p.run(async () => {
      await action();
      reload((n) => n + 1);
    });
  }
  function toggle(enabled: boolean, action: () => Promise<unknown>) {
    return (
      <button
        className="status-switch"
        role="switch"
        aria-label="Enabled"
        aria-checked={enabled}
        disabled={p.busy}
        onClick={() => mutate(action)}
      >
        <span />
      </button>
    );
  }
  function openThread(id: string, title: string, bot_id: string | null) {
    return p.open({
      id,
      title,
      bot_id,
      pinned: false,
      archived: false,
      unread: false,
      updated_at: 0,
    });
  }
  if (editor)
    return (
      <BotEditor
        {...p}
        bot={editor.bot}
        apps={apps}
        servers={servers}
        close={() => edit(null)}
      />
    );
  if (memory)
    return (
      <>
        <header className="settings-title">
          <button disabled={p.busy} onClick={() => inspect(null)}>
            <ChevronLeft />
            Back
          </button>
          <h1>Edit memory</h1>
        </header>
        <section className="mobile-settings memory-editor">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const content = String(
                new FormData(e.currentTarget).get("content"),
              ).trim();
              if (content)
                void p.run(async () => {
                  await invoke("update_memory", {
                    request: { id: memory.id, content },
                  });
                  setMemories((rows) =>
                    rows.map((m) =>
                      m.id === memory.id ? { ...m, content } : m,
                    ),
                  );
                  inspect(null);
                });
            }}
          >
            <label>
              {memory.category}
              <textarea name="content" required defaultValue={memory.content} />
            </label>
            <button className="dbtn pri" disabled={p.busy}>
              Save memory
            </button>
          </form>
          <MemoryActions id={memory.id} change={mutate} />
          <Confirm
            label="Delete memory"
            onConfirm={() =>
              mutate(async () => {
                await call("delete_memory", { id: memory.id });
                inspect(null);
              })
            }
          />
        </section>
      </>
    );
  return (
    <>
      <header className="settings-title">
        <button disabled={p.busy} onClick={p.exit}>
          <ChevronLeft size={20} />
          Back
        </button>
        <h1>{tab}</h1>
        {tab === "Bots" && p.bots.length > 0 && (
          <button
            aria-label="New bot"
            disabled={p.busy}
            onClick={() => showEditor(null)}
          >
            <Plus />
          </button>
        )}
      </header>
      {tab === "Memories" && (
        <label className="filter">
          <Search size={18} />
          <input
            type="search"
            value={query}
            placeholder="Search memories"
            onChange={(e) => {
              search(e.target.value);
              setLimit(pageSize);
              content.current?.scrollTo(0, 0);
            }}
          />
        </label>
      )}
      <section key={tab} ref={content} className="mobile-settings">
        {loading ? (
          <p>Loading…</p>
        ) : failure ? (
          <div role="alert">
            {failure}
            <button className="dbtn" onClick={() => reload((v) => v + 1)}>
              Retry
            </button>
          </div>
        ) : (
          <>
            {tab === "Bots" &&
              (!p.bots.length ? (
                <div className="bot-intro">
                  <div className="bot-trio">
                    {(["sky", "yellow", "mint"] as const).map((color) => (
                      <AvatarFace key={color} mood="idle" color={color} still />
                    ))}
                  </div>
                  <h2>Create your first bot</h2>
                  <p>
                    Give a bot a job, like planning trips or reviewing drafts.
                    You choose its instructions and the tools it can use.
                  </p>
                  <button
                    className="dbtn pri"
                    disabled={p.busy}
                    onClick={() => showEditor(null)}
                  >
                    <Plus size={19} />
                    New bot
                  </button>
                </div>
              ) : (
                p.bots.map((bot) => (
                  <article key={bot.id} className="bot-card">
                    <div className="setting-row">
                      <AvatarFace
                        mood="idle"
                        color={normalizeBotColor(bot.avatar_color)}
                        still
                      />
                      <h3>{bot.name}</h3>
                      <button
                        aria-label={"Edit " + bot.name}
                        disabled={p.busy}
                        onClick={() => showEditor(bot)}
                      >
                        <Pencil size={18} />
                      </button>
                    </div>
                    {bot.description && <p>{bot.description}</p>}
                    <button
                      className="dbtn"
                      disabled={p.busy || !bot.enabled}
                      onClick={() => void p.run(() => p.start(bot))}
                    >
                      <MessageCircle size={16} />{" "}
                      {bot.enabled ? "Chat" : "Disabled"}
                    </button>
                  </article>
                ))
              ))}
            {tab === "Apps" && (
              <>
                <AddService change={mutate} />
                <button
                  className="dbtn"
                  disabled={p.busy}
                  onClick={() => reload((v) => v + 1)}
                >
                  Refresh connections
                </button>
                {(
                  [
                    ["Connected apps", apps],
                    ["MCP servers", servers],
                  ] as const
                ).map(([label, rows]) => (
                  <div key={label} className="app-group">
                    <h3>{label}</h3>
                    {rows.length === 0 ? (
                      <p>None added yet.</p>
                    ) : (
                      rows.map((item) => (
                        <Service
                          item={item}
                          change={mutate}
                          key={"slug" in item ? item.slug : item.id}
                        >
                          <span className="setting-row">
                            <ServiceIcon item={item} />
                            <b>{item.name}</b>
                            {item.connected ? (
                              <CheckCircle2
                                size={18}
                                aria-label="Connected"
                                className="connected"
                              />
                            ) : (
                              <small>Offline</small>
                            )}
                          </span>
                        </Service>
                      ))
                    )}
                  </div>
                ))}
              </>
            )}
            {tab === "Memories" && (
              <>
                <div className="memory-count">
                  {results.length}{" "}
                  {results.length === 1 ? "memory" : "memories"}
                </div>
                {results.slice(0, limit).map((m) => (
                  <button
                    key={m.id}
                    className="memory-row"
                    onClick={() => inspect(m)}
                  >
                    <span>
                      <small>{m.category}</small>
                      <span>{m.content}</span>
                    </span>
                    <ChevronRight size={18} />
                  </button>
                ))}
                {limit < results.length && (
                  <button
                    className="dbtn more"
                    onClick={() => setLimit((n) => n + pageSize)}
                  >
                    Show more
                  </button>
                )}
              </>
            )}
            {tab === "Routines" && (
              <>
                <details>
                  <summary>New routine</summary>
                  <form
                    onSubmit={(e) => {
                      e.preventDefault();
                      const data = new FormData(e.currentTarget);
                      mutate(() =>
                        invoke("create_routine", {
                          request: {
                            label: data.get("label"),
                            prompt: data.get("prompt"),
                            schedule: data.get("schedule"),
                            bot_id: data.get("bot") || null,
                          },
                        }),
                      );
                    }}
                  >
                    <input name="label" placeholder="Routine name" required />
                    <textarea
                      name="prompt"
                      placeholder="What should happen?"
                      required
                    />
                    <label>
                      Schedule (cron)
                      <input
                        name="schedule"
                        placeholder="0 9 * * 1-5"
                        required
                      />
                    </label>
                    <select name="bot" aria-label="Routine bot">
                      <option value="">Thingy</option>
                      {p.bots
                        .filter((b) => b.enabled)
                        .map((b) => (
                          <option key={b.id} value={b.id}>
                            {b.name}
                          </option>
                        ))}
                    </select>
                    <button className="dbtn pri" disabled={p.busy}>
                      Create routine
                    </button>
                  </form>
                </details>
                {!routines.length && <p>No routines yet.</p>}
                {routines.map((r) => (
                  <article key={r.id}>
                    <h3>{r.label}</h3>
                    <details>
                      <summary>Edit routine</summary>
                      <form
                        onSubmit={(e) => {
                          e.preventDefault();
                          const data = new FormData(e.currentTarget);
                          mutate(() =>
                            call("update_routine", {
                              id: r.id,
                              label: data.get("label"),
                              schedule: data.get("schedule"),
                              bot_id: data.get("bot") || null,
                              clear_bot: !data.get("bot"),
                            }),
                          );
                        }}
                      >
                        <label>
                          Name
                          <input name="label" required defaultValue={r.label} />
                        </label>
                        <label>
                          Schedule
                          <input
                            name="schedule"
                            required
                            defaultValue={r.schedule}
                          />
                        </label>
                        <label>
                          Bot
                          <select name="bot" defaultValue={r.bot_id ?? ""}>
                            <option value="">Thingy</option>
                            {p.bots.map((bot) => (
                              <option key={bot.id} value={bot.id}>
                                {bot.name}
                              </option>
                            ))}
                          </select>
                        </label>
                        <button className="dbtn" disabled={p.busy}>
                          Save routine
                        </button>
                      </form>
                    </details>
                    <Confirm
                      label="Run now"
                      onConfirm={() =>
                        void p.run(async () =>
                          openThread(
                            await call<string>("run_routine", { id: r.id }),
                            r.label,
                            r.bot_id,
                          ),
                        )
                      }
                    />
                    <Confirm
                      label="Delete routine"
                      onConfirm={() =>
                        mutate(() => call("delete_routine", { id: r.id }))
                      }
                    />
                    <p>
                      {r.schedule} ·{" "}
                      {p.bots.find((b) => b.id === r.bot_id)?.name ?? "Thingy"}
                    </p>
                    <details>
                      <summary>Instructions</summary>
                      <p>{r.prompt}</p>
                    </details>
                    {toggle(r.enabled, () =>
                      invoke("update_routine", {
                        request: {
                          id: r.id,
                          enabled: !r.enabled,
                          clear_bot: false,
                        },
                      }),
                    )}
                    <button
                      className="dbtn"
                      disabled={p.busy}
                      onClick={() =>
                        void p.run(async () =>
                          openThread(
                            await invoke<string>("open_routine", {
                              request: { id: r.id },
                            }),
                            r.label,
                            r.bot_id,
                          ),
                        )
                      }
                    >
                      Open chat
                    </button>
                  </article>
                ))}
              </>
            )}
            {tab === "Skills" && (
              <>
                {!skills.length && <p>No skills yet.</p>}
                {skills.map((s) => (
                  <article key={s.id}>
                    <h3>{s.name}</h3>
                    <details>
                      <summary>Edit skill</summary>
                      <form
                        onSubmit={(e) => {
                          e.preventDefault();
                          const data = new FormData(e.currentTarget);
                          mutate(() =>
                            call("update_skill", {
                              id: s.id,
                              name: data.get("name"),
                              description: data.get("description"),
                              body: data.get("body"),
                            }),
                          );
                        }}
                      >
                        <label>
                          Name
                          <input name="name" required defaultValue={s.name} />
                        </label>
                        <label>
                          Description
                          <input
                            name="description"
                            defaultValue={s.description}
                          />
                        </label>
                        <label>
                          Instructions
                          <textarea
                            name="body"
                            required
                            rows={7}
                            defaultValue={s.body}
                          />
                        </label>
                        <button className="dbtn" disabled={p.busy}>
                          Save skill
                        </button>
                      </form>
                      <Confirm
                        label="Undo changes"
                        onConfirm={() =>
                          mutate(() => call("undo_skill", { id: s.id }))
                        }
                      />
                      <Confirm
                        label="Delete skill"
                        onConfirm={() =>
                          mutate(() => call("delete_skill", { id: s.id }))
                        }
                      />
                    </details>
                    <p className="skill-description">{s.description}</p>
                    {toggle(s.enabled, () =>
                      invoke("update_skill", {
                        request: { id: s.id, enabled: !s.enabled },
                      }),
                    )}
                    <details>
                      <summary>Instructions</summary>
                      <p>{s.body}</p>
                    </details>
                  </article>
                ))}
              </>
            )}
            {tab === "Webhooks" && (
              <>
                <HookEditor hook={null} change={mutate} bots={p.bots} />
                {!hooks.length && <p>No webhooks yet.</p>}
                {hooks.map((h) => (
                  <article key={h.id}>
                    <h3>{h.name}</h3>
                    <HookEditor hook={h} change={mutate} bots={p.bots} />
                    {h.prompt && (
                      <details>
                        <summary>Instructions</summary>
                        <p>{h.prompt}</p>
                      </details>
                    )}
                    {toggle(h.enabled, () =>
                      invoke("enable_webhook", {
                        id: h.id,
                        enabled: !h.enabled,
                      }),
                    )}
                    {h.chat_id && (
                      <button
                        className="dbtn"
                        disabled={p.busy}
                        onClick={() =>
                          void p.run(async () => {
                            if (h.chat_id)
                              await openThread(h.chat_id, h.name, h.bot_id);
                          })
                        }
                      >
                        Open chat
                      </button>
                    )}
                  </article>
                ))}
              </>
            )}
          </>
        )}
      </section>
      <nav className="settings-nav" aria-label="Settings">
        {tabs.map((t) => {
          const Icon = icons[t];
          return (
            <button
              key={t}
              aria-label={t}
              aria-current={tab === t ? "page" : false}
              disabled={p.busy}
              onClick={() => {
                if (t === tab) {
                  content.current?.scrollTo(0, 0);
                  return;
                }
                setLoading(true);
                select(t);
              }}
            >
              <span>
                <Icon size={21} />
              </span>
              {labels[t]}
            </button>
          );
        })}
      </nav>
    </>
  );
}

function BotEditor(
  p: Props & {
    bot: Bot | null;
    apps: App[];
    servers: Server[];
    close: () => void;
  },
) {
  const [draft, set] = useState(() =>
    p.bot ? botDraftFrom(p.bot) : emptyBotDraft(),
  );
  const [confirm, ask] = useState(false);
  const [error, fail] = useState("");
  function save() {
    const checked = validateBotDraft(draft);
    if (checked.kind === "error") {
      fail(checked.message);
      return;
    }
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
      p.changeBots([...p.bots.filter((b) => b.id !== saved.id), saved]);
      p.close();
    });
  }
  function remove(bot: Bot) {
    void p.run(async () => {
      await invoke("delete_bot", { request: { id: bot.id } });
      p.changeBots(p.bots.filter((b) => b.id !== bot.id));
      p.close();
      await p.refresh();
    });
  }
  function choice(
    field: "builtin_tools" | "apps" | "mcp_servers",
    id: string,
    label: string,
    service: App | Server | null = null,
  ) {
    return (
      <label className="choice" key={id}>
        <input
          type="checkbox"
          checked={draft[field].includes(id)}
          onChange={() =>
            set({ ...draft, [field]: toggleItem(draft[field], id) })
          }
        />
        {service && <ServiceIcon item={service} />}
        {label}
      </label>
    );
  }
  return (
    <>
      <header className="settings-title">
        <button className="dbtn" disabled={p.busy} onClick={p.close}>
          Cancel
        </button>
        <h1>{p.bot ? "Edit bot" : "New bot"}</h1>
        <button className="dbtn pri" disabled={p.busy} onClick={save}>
          Save bot
        </button>
      </header>
      <section className="mobile-settings bot-editor">
        {error && (
          <p role="alert" className="derr">
            {error}
          </p>
        )}
        <label>
          Name
          <input
            value={draft.name}
            onChange={(e) => set({ ...draft, name: e.target.value })}
          />
        </label>
        <label>
          Description
          <input
            value={draft.description}
            onChange={(e) => set({ ...draft, description: e.target.value })}
          />
        </label>
        <label>
          Instructions
          <textarea
            value={draft.instructions}
            onChange={(e) => set({ ...draft, instructions: e.target.value })}
          />
        </label>
        <div className="bot-colors">
          {BOT_COLORS.map((c) => (
            <button
              className="dbtn"
              key={c.id}
              aria-label={c.label}
              aria-pressed={draft.avatar_color === c.id}
              onClick={() => set({ ...draft, avatar_color: c.id })}
            >
              <AvatarFace mood="idle" color={c.id} still />
            </button>
          ))}
        </div>
        <label>
          Model
          <select
            value={draft.model}
            onChange={(e) => set({ ...draft, model: e.target.value })}
          >
            <option value="">Default</option>
            {p.models.map((m) => (
              <option key={m.id} value={m.id}>
                {m.name}
              </option>
            ))}
          </select>
        </label>
        {p.bot && (
          <label className="choice">
            <input
              type="checkbox"
              checked={draft.enabled}
              onChange={() => set({ ...draft, enabled: !draft.enabled })}
            />
            Enabled
          </label>
        )}
        <h3>Tools</h3>
        {BOT_TOOL_GROUPS.map((t) => choice("builtin_tools", t.id, t.label))}
        <h3>Connected apps and servers</h3>
        {p.apps
          .filter((a) => a.connected)
          .map((a) => choice("apps", a.slug, a.name, a))}
        {p.servers
          .filter((s) => s.connected)
          .map((s) => choice("mcp_servers", s.id, s.name, s))}
        {p.bot && (
          <button
            className="dbtn warn"
            disabled={p.busy}
            onClick={() => {
              if (confirm && p.bot) remove(p.bot);
              else ask(true);
            }}
          >
            {confirm ? "Confirm deletion" : "Delete bot"}
          </button>
        )}
      </section>
    </>
  );
}

function HookEditor({
  hook,
  change,
  bots,
}: {
  hook: Hook | null;
  change: (action: () => Promise<unknown>) => void;
  bots: Bot[];
}) {
  return (
    <details>
      <summary>{hook ? "Edit webhook" : "New webhook"}</summary>
      {hook && <p>{hook.url}</p>}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const form = e.currentTarget,
            data = new FormData(form);
          const fields = {
            name: data.get("name"),
            prompt: data.get("prompt") || null,
            bot_id: data.get("bot") || null,
            secret: data.get("secret") || null,
          };
          change(async () => {
            if (hook)
              await call("update_hook", {
                ...fields,
                id: hook.id,
                clear_prompt: !fields.prompt,
                clear_bot: !fields.bot_id,
              });
            else await call("create_hook", fields);
            form.reset();
          });
        }}
      >
        <label>
          Name
          <input name="name" defaultValue={hook?.name ?? ""} required />
        </label>
        <label>
          Instructions
          <textarea name="prompt" defaultValue={hook?.prompt ?? ""} />
        </label>
        <label>
          Bot
          <select name="bot" defaultValue={hook?.bot_id ?? ""}>
            <option value="">Thingy</option>
            {bots.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name}
              </option>
            ))}
          </select>
        </label>
        <label>
          {hook?.has_secret ? "Replace secret" : "Secret"}
          <input
            name="secret"
            type="password"
            autoComplete="off"
            required={!hook}
          />
        </label>
        <button className="dbtn">Save webhook</button>
      </form>
      {hook && (
        <Confirm
          label="Delete webhook"
          onConfirm={() => change(() => call("delete_hook", { id: hook.id }))}
        />
      )}
    </details>
  );
}
