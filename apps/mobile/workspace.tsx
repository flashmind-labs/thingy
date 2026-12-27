import { useEffect, useState, type ReactNode } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import {
  Activity,
  Blocks,
  Bot as BotIcon,
  BookOpen,
  Brain,
  CalendarClock,
  ChartNoAxesColumn,
  Cpu,
  KeyRound,
  LayoutDashboard,
  MessageCircle,
  MonitorSmartphone,
  Plug,
  ScanLine,
  Search,
  ShieldCheck,
  Trash2,
  Waypoints,
  Webhook,
} from "lucide-react";
import {
  buildPersonChatPrompt,
  buildProfileChatPrompt,
} from "../desktop/src/lists/profile-state.ts";
import { ProfileView } from "../desktop/src/lists/profile-view.tsx";
import type {
  DesktopUserProfile,
  ProfileTab,
  PersonProfile,
} from "../desktop/src/lists/profile-state.ts";
import type { Dashboard } from "../desktop/src/lists/dashboards-state.ts";
import { THEME_TOKENS } from "../desktop/src/lists/dashboard-page-state.ts";
import { OpenUiBlock } from "../desktop/src/ui/openui.tsx";
import { THINKING_PICKS } from "../desktop/src/chat/thinking-state.ts";
import {
  MODEL_USES,
  type ListedModel,
} from "../desktop/src/settings/models-state.ts";
import { OpenRouterRouting } from "../desktop/src/settings/providers-view.tsx";
import type { RoutedModels } from "../desktop/src/settings/providers-state.ts";
import { SecretsView } from "../desktop/src/settings/secrets-view.tsx";
import type { Secret } from "../desktop/src/settings/secrets-state.ts";
import { useHold } from "../desktop/src/ui/hold.ts";
import { call, Loaded, useRead, type Screen } from "./read";
import { Confirm, Empty, Group, Page, Pick, Row, Sheet, Switch } from "./ui";

type Allow = { name: string; host: string };
function Secrets({
  initial,
  allows,
}: {
  initial: Omit<Secret, "always">[];
  allows: Allow[];
}) {
  const [rows, update] = useState(() =>
    initial.map((s) => ({
      ...s,
      always: allows.filter((a) => a.name === s.name).map((a) => a.host),
    })),
  );
  return <SecretsView secrets={rows} update={update} />;
}
/// The screens drawn here.
export type WorkPage =
  | "Settings"
  | "Providers"
  | "Secrets"
  | "Profile"
  | "Dashboards"
  | "Models"
  | "Usage"
  | "Devices"
  | "Diagnostics"
  | "Memory connections"
  | "Grants";
/// The lists the assistant works from, which have screens of their own.
export type ListPage =
  "Bots" | "Memories" | "Routines" | "Skills" | "Apps" | "Webhooks";
type Props = Screen & {
  providers: ReactNode;
  /** Opens a screen over this one. */
  show: (page: WorkPage | ListPage) => void;
  link: () => void;
  open: (id: string | null, title: string, text: string) => Promise<void>;
};

const hub: readonly {
  label: string;
  rows: readonly {
    page: WorkPage | ListPage;
    Icon: typeof Brain;
  }[];
}[] = [
  {
    label: "Assistant",
    rows: [
      { page: "Bots", Icon: BotIcon },
      { page: "Memories", Icon: Brain },
      { page: "Memory connections", Icon: Waypoints },
      { page: "Routines", Icon: CalendarClock },
      { page: "Skills", Icon: BookOpen },
    ],
  },
  {
    label: "Connections",
    rows: [
      { page: "Apps", Icon: Blocks },
      { page: "Webhooks", Icon: Webhook },
      { page: "Secrets", Icon: KeyRound },
      { page: "Grants", Icon: ShieldCheck },
    ],
  },
  {
    label: "Models",
    rows: [
      { page: "Models", Icon: Cpu },
      { page: "Providers", Icon: Plug },
      { page: "Usage", Icon: ChartNoAxesColumn },
    ],
  },
];

function SettingsHub(p: Props) {
  const [, redraw] = useState(0);
  const saved = (key: string, unset: string) =>
    localStorage.getItem(key) ?? unset;
  function save(key: string, value: string) {
    localStorage.setItem(key, value);
    redraw((n) => n + 1);
  }
  const notify = saved("notify", "on") !== "off";
  return (
    <Page title="Settings" back={p.back} busy={p.busy}>
      {hub.map(({ label, rows }) => (
        <Group key={label} label={label}>
          {rows.map(({ page, Icon }) => (
            <Row
              key={page}
              title={page}
              icon={<Icon size={20} />}
              open={() => p.show(page)}
            />
          ))}
        </Group>
      ))}
      <Group label="This phone">
        <Pick
          label="Appearance"
          value={saved("appearance", "system")}
          options={[
            ["system", "System"],
            ["dark", "Dark"],
            ["light", "Light"],
          ]}
          change={(value) => {
            save("appearance", value);
            window.dispatchEvent(new Event("appearance"));
          }}
        />
        <Pick
          label="Tool details"
          value={saved("details", "simple")}
          options={[
            ["simple", "Collapsed"],
            ["full", "Expanded"],
          ]}
          change={(value) => save("details", value)}
        />
        <Row
          title="Notify me about other chats"
          end={
            <Switch
              label="Notify me about other chats"
              on={notify}
              change={() => save("notify", notify ? "off" : "on")}
            />
          }
        />
      </Group>
      <Group label="Devices">
        <Row
          title="Devices"
          icon={<MonitorSmartphone size={20} />}
          open={() => p.show("Devices")}
        />
        <Row
          title="Link a device"
          icon={<ScanLine size={20} />}
          busy={p.busy}
          open={p.link}
        />
        <Row
          title="Diagnostics"
          icon={<Activity size={20} />}
          open={() => p.show("Diagnostics")}
        />
      </Group>
    </Page>
  );
}

function Profile({ run, busy, open, back }: Props) {
  const [tab, select] = useState<ProfileTab>("you"),
    [search, find] = useState(""),
    [person, choose] = useState<string | null>(null);
  const [data, set] = useState<DesktopUserProfile | null>(null);
  const [error, fail] = useState("");
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  async function load() {
    const p = await call<DesktopUserProfile>("profile");
    set({
      ...p,
      system_timezone: zone,
      timezone_manual: p.timezone !== zone,
      location_sharing: null,
    });
    fail("");
  }
  useEffect(() => {
    const refresh = () => void load().catch((e) => fail(String(e)));
    refresh();
    if (!data?.curating) return;
    const timer = setInterval(refresh, 5000);
    return () => clearInterval(timer);
  }, [data?.curating]);
  async function save<T>(cmd: string, request: object) {
    let result: T | null = null;
    await run(async () => {
      result = await call<T>(cmd, request);
      await load();
    });
    return result;
  }
  return (
    <Page title="Profile" back={back} busy={busy} className="profile-host">
      <ProfileView
        data={data}
        busy={busy}
        loaded={!!data || !!error}
        error={error}
        tab={tab}
        onTab={select}
        peopleQuery={search}
        onPeopleQuery={find}
        selectedPersonId={person}
        onSelectPerson={choose}
        onSetTimezone={(timezone) =>
          void save("timezone", { timezone: timezone ?? zone })
        }
        onShareLocation={() => undefined}
        onChatProfile={() =>
          void run(() => open(null, "Profile", buildProfileChatPrompt()))
        }
        onChatPerson={(person) =>
          void run(() => open(null, person.name, buildPersonChatPrompt(person)))
        }
        onSavePersonNotes={async (
          { id, entity_id, name, relation, summary, aliases, relations },
          facts,
        ) =>
          (await save<PersonProfile>("save_person", {
            id,
            entity_id,
            name,
            relation,
            summary,
            aliases,
            relations,
            facts,
          })) !== null
        }
        onCurate={() => void save("curate", {})}
        onSaveEntry={async (id, section, text, detail) =>
          (await save("save_entry", { id, section, text, detail })) !== null
        }
        onDeleteEntry={(id) => void save("delete_entry", { id })}
        onSavePerson={(draft) => save<PersonProfile>("save_person", draft)}
        onDeletePerson={(id) => void save("delete_person", { id })}
      />
    </Page>
  );
}

type Devices = {
  id: string;
  name: string;
  this_device: boolean;
  primary: boolean;
};
type Grant = {
  id: string;
  routine: string;
  app: string;
  action: string;
  fields: { label: string; value: string }[];
};
type Job = {
  job: string;
  setting: { model: string; picked: boolean; thinking: string | null };
};
type Owner = { can_change: boolean; jobs: Job[] };
type Totals = {
  account: {
    today: number | null;
    week: number | null;
    month: number | null;
    total: number | null;
  };
};
type Balance = { remaining: number | null; used: number | null };
type Link = {
  id: string;
  subject: { name: string } | null;
  predicate: string;
  object: { name: string } | null;
};
const money = (n: number | null) =>
  n === null
    ? "Unavailable"
    : new Intl.NumberFormat(undefined, {
        style: "currency",
        currency: "USD",
      }).format(n);

function Models(p: Props) {
  const owner = useRead(() => call<Owner>("owner_models"));
  const catalog = useRead(() =>
    call<{ models: ListedModel[]; decision_models: ListedModel[] }>("models"),
  );
  function set(cmd: string, request: object) {
    void p.run(async () => {
      await call(cmd, request);
      await owner.reload();
    });
  }
  return (
    <Page title="Models" back={p.back} busy={p.busy}>
      <Loaded from={owner}>
        {({ can_change, jobs }) => (
          <Loaded from={catalog}>
            {({ models, decision_models }) => (
              <>
                {jobs.map(({ job, setting }) => {
                  const use = MODEL_USES.find((u) => u.use === job);
                  const known = job === "decisions" ? decision_models : models;
                  const name = known.find((m) => m.id === setting.model)?.name;
                  return (
                    <Group
                      key={job}
                      label={use?.title ?? job.replaceAll("_", " ")}
                      note={use?.about ?? ""}
                    >
                      <Pick
                        label="Model"
                        value={setting.picked ? setting.model : ""}
                        options={[
                          [
                            "",
                            setting.picked
                              ? "Default"
                              : "Default (" + (name ?? setting.model) + ")",
                          ],
                          ...known.map((m) => [m.id, m.name] as const),
                        ]}
                        busy={!can_change || p.busy}
                        change={(model) =>
                          set("set_model", { kind: job, model: model || null })
                        }
                      />
                      {job !== "decisions" && (
                        <Pick
                          label="Thinking"
                          value={setting.thinking ?? ""}
                          options={[
                            ["", "Default"],
                            ...THINKING_PICKS.map(
                              (l) => [l.pick, l.label] as const,
                            ),
                          ]}
                          busy={!can_change || p.busy}
                          change={(thinking) =>
                            set("set_thinking", {
                              kind: job,
                              thinking: thinking || null,
                            })
                          }
                        />
                      )}
                    </Group>
                  );
                })}
              </>
            )}
          </Loaded>
        )}
      </Loaded>
    </Page>
  );
}

function Providers(p: Props) {
  const routed = useRead(() => call<RoutedModels>("routed_models"));
  return (
    <Page title="Providers" back={p.back} busy={p.busy}>
      {p.providers}
      <Loaded from={routed}>{(data) => <OpenRouterRouting routed={data} />}</Loaded>
    </Page>
  );
}

function SecretsPage(p: Props) {
  const secrets = useRead(async () => {
    const [initial, allows] = await Promise.all([
      call<Omit<Secret, "always">[]>("secrets_list"),
      call<Allow[]>("secret_allows"),
    ]);
    return { initial, allows };
  });
  return (
    <Page title="Secrets" back={p.back} busy={p.busy} className="secrets-host">
      <Loaded from={secrets}>{(data) => <Secrets {...data} />}</Loaded>
    </Page>
  );
}

function DevicesPage(p: Props) {
  const devices = useRead(() => call<Devices[]>("devices"));
  return (
    <Page title="Devices" back={p.back} busy={p.busy}>
      <Loaded from={devices}>
        {(rows) => (
          <Group>
            {rows.map((d) =>
              d.this_device || d.primary ? (
                <Row
                  key={d.id}
                  title={d.name}
                  value={d.this_device ? "This device" : "Primary"}
                />
              ) : (
                <Confirm
                  key={d.id}
                  label={"Unlink " + d.name}
                  text="It is signed out, and drops its copy of your chats."
                  danger
                  busy={p.busy}
                  confirm={() =>
                    void p.run(async () => {
                      await call("remove_device", { id: d.id });
                      await devices.reload();
                    })
                  }
                />
              ),
            )}
          </Group>
        )}
      </Loaded>
      <Group>
        <Row
          title="Link a device"
          icon={<ScanLine size={20} />}
          busy={p.busy}
          open={p.link}
        />
      </Group>
    </Page>
  );
}

const periods: readonly (readonly [keyof Totals["account"], string])[] = [
  ["today", "Today"],
  ["week", "This week"],
  ["month", "This month"],
  ["total", "All time"],
];
function Usage(p: Props) {
  const balance = useRead(() => call<Balance>("credits"));
  const totals = useRead(() => call<Totals>("usage"));
  return (
    <Page title="Usage" back={p.back} busy={p.busy}>
      <Loaded from={balance}>
        {(b) => (
          <Group label="Credits">
            <Row title="Remaining" value={money(b.remaining)} />
            <Row title="Used" value={money(b.used)} />
          </Group>
        )}
      </Loaded>
      <Loaded from={totals}>
        {({ account }) => (
          <Group label="Spending">
            {periods.map(([period, name]) => (
              <Row key={period} title={name} value={money(account[period])} />
            ))}
          </Group>
        )}
      </Loaded>
    </Page>
  );
}

function Grants(p: Props) {
  const grants = useRead(() => call<Grant[]>("grants"));
  return (
    <Page title="Grants" back={p.back} busy={p.busy}>
      <Loaded from={grants}>
        {(rows) =>
          rows.length ? (
            <>
              {rows.map((g) => (
                <Group key={g.id} label={g.routine}>
                  <Row
                    title={g.action.replace(/ for a routine$/, "")}
                    detail={g.app}
                  />
                  {g.fields.map((f, i) => (
                    <Row key={i} title={f.value} detail={f.label} />
                  ))}
                  <Confirm
                    label="Revoke grant"
                    text="The routine asks before each of these again."
                    danger
                    busy={p.busy}
                    confirm={() =>
                      void p.run(async () => {
                        await call("revoke", { id: g.id });
                        await grants.reload();
                      })
                    }
                  />
                </Group>
              ))}
            </>
          ) : (
            <Empty title="No grants yet" icon={<ShieldCheck size={40} />}>
              <p>Thingy asks in a chat when a routine needs one.</p>
            </Empty>
          )
        }
      </Loaded>
    </Page>
  );
}

/// Whether `dashboard` is a web page this phone can show. iOS keeps the notice in `source`.
const opensPage = (dashboard: Dashboard) =>
  dashboard.format === "html" && /Android/.test(navigator.userAgent);

/// Shows the page of `dashboard` over the app, in the app's colors.
function openPage({ id, title }: Dashboard, openChat: () => void) {
  const style = getComputedStyle(document.documentElement);
  const tokens = Object.fromEntries(
    THEME_TOKENS.map((name) => [
      name,
      style.getPropertyValue(`--${name}`).trim(),
    ]),
  );
  const theme = { dark: style.colorScheme === "dark", tokens };
  const chat = new Channel<null>();
  chat.onmessage = openChat;
  return invoke<void>("open_dashboard_page", { id, title, theme, chat });
}

/// A saved dashboard: a tap opens it, holding it offers to delete it.
function DashboardRow({
  dashboard: d,
  busy,
  open,
  remove,
}: {
  dashboard: Dashboard;
  busy: boolean;
  open: () => void;
  remove: () => void;
}) {
  const [held, hold] = useState(false);
  const press = useHold(open, () => hold(true));
  return (
    <div className="row">
      <button type="button" className="row-main" disabled={busy} {...press}>
        <span className="row-icon">
          <LayoutDashboard size={20} />
        </span>
        <span className="row-text">
          <b>{d.title}</b>
          {d.description && <small>{d.description}</small>}
        </span>
      </button>
      {held && (
        <Sheet label={d.title} close={() => hold(false)}>
          <p>Deleting a dashboard cannot be undone.</p>
          <div className="acts">
            <button className="dbtn" onClick={() => hold(false)}>
              Cancel
            </button>
            <button
              className="dbtn stop"
              onClick={() => {
                hold(false);
                remove();
              }}
            >
              <Trash2 size={18} />
              Delete dashboard
            </button>
          </div>
        </Sheet>
      )}
    </div>
  );
}

function Dashboards(p: Props) {
  const [shown, show] = useState<Dashboard | null>(null);
  const list = useRead(() => call<Dashboard[]>("dashboards"));
  if (shown) {
    const d = shown;
    const open = (text: string) =>
      void p.run(() => p.open(d.chat_id, d.title, text));
    return (
      <Page
        title={d.title}
        back={() => show(null)}
        busy={p.busy}
        action={
          <button aria-label="Open chat" onClick={() => open("")}>
            <MessageCircle size={22} />
          </button>
        }
      >
        <OpenUiBlock
          source={d.source}
          streaming={false}
          onAction={(text) =>
            open('[Dashboard "' + d.title + '" (id: ' + d.id + ")] " + text)
          }
        />
      </Page>
    );
  }
  return (
    <Page title="Dashboards" back={p.back} busy={p.busy}>
      <Loaded from={list}>
        {(rows) =>
          rows.length ? (
            <Group note="Press and hold a dashboard to delete it.">
              {rows.map((d) => (
                <DashboardRow
                  key={d.id}
                  dashboard={d}
                  busy={p.busy}
                  open={() => {
                    // A web page covers the app itself: closing it returns here.
                    if (opensPage(d))
                      void p.run(() =>
                        openPage(
                          d,
                          () =>
                            void p.run(() => p.open(d.chat_id, d.title, "")),
                        ),
                      );
                    else show(d);
                  }}
                  remove={() =>
                    void p.run(async () => {
                      await call("delete_dashboard", { id: d.id });
                      await list.reload();
                    })
                  }
                />
              ))}
            </Group>
          ) : (
            <Empty
              title="No dashboards yet"
              icon={<LayoutDashboard size={40} />}
            >
              <p>Ask Thingy in a chat to make one.</p>
            </Empty>
          )
        }
      </Loaded>
    </Page>
  );
}

function Connections(p: Props) {
  const [query, filter] = useState("");
  const links = useRead(() => call<Link[]>("graph"));
  return (
    <Page title="Memory connections" back={p.back} busy={p.busy}>
      <Loaded from={links}>
        {(rows) => (
          <>
            <label className="filter">
              <Search size={18} />
              <input
                type="search"
                placeholder="Find a connection"
                value={query}
                onChange={(e) => filter(e.target.value)}
              />
            </label>
            <Group>
              {rows
                .flatMap((l) =>
                  l.subject && l.object
                    ? [
                        {
                          id: l.id,
                          from: l.subject.name,
                          to:
                            l.predicate.replaceAll("_", " ") +
                            " " +
                            l.object.name,
                        },
                      ]
                    : [],
                )
                .filter((l) =>
                  (l.from + " " + l.to)
                    .toLowerCase()
                    .includes(query.trim().toLowerCase()),
                )
                .slice(0, 200)
                .map((l) => (
                  <Row
                    key={l.id}
                    title={l.from}
                    detail={l.to}
                    leads={false}
                    open={() => filter(l.from)}
                  />
                ))}
            </Group>
          </>
        )}
      </Loaded>
    </Page>
  );
}

export function Workspace({ page, ...p }: Props & { page: WorkPage }) {
  switch (page) {
    case "Settings":
      return <SettingsHub {...p} />;
    case "Providers":
      return <Providers {...p} />;
    case "Secrets":
      return <SecretsPage {...p} />;
    case "Profile":
      return <Profile {...p} />;
    case "Models":
      return <Models {...p} />;
    case "Diagnostics":
      return <Diagnostics {...p} />;
    case "Devices":
      return <DevicesPage {...p} />;
    case "Usage":
      return <Usage {...p} />;
    case "Grants":
      return <Grants {...p} />;
    case "Dashboards":
      return <Dashboards {...p} />;
    case "Memory connections":
      return <Connections {...p} />;
  }
}

function Diagnostics(p: Props) {
  const [status, setStatus] = useState(""),
    [copy, setCopy] = useState("");
  const [attempt, check] = useState(0);
  useEffect(() => {
    let active = true;
    const start = performance.now();
    setStatus("");
    setCopy("");
    invoke("devices", { request: {} }).then(
      () => {
        if (active)
          setStatus(
            "Connected in " + Math.round(performance.now() - start) + " ms",
          );
      },
      () => {
        if (active) setStatus("Could not read linked devices");
      },
    );
    return () => {
      active = false;
    };
  }, [attempt]);
  const summary = [
    "Thingy mobile",
    navigator.userAgent.includes("Android") ? "Android" : "WebKit",
    innerWidth + " x " + innerHeight,
    "Network " + (navigator.onLine ? "online" : "offline"),
    status,
  ].join("\n");
  return (
    <Page title="Diagnostics" back={p.back} busy={p.busy}>
      <Group label="Connection check">
        <pre className="prose">{summary}</pre>
      </Group>
      <p className="group-note" role="status">
        {status ? copy : "Checking…"}
      </p>
      <Group>
        <Row
          title="Check again"
          busy={!status}
          leads={false}
          open={() => check((n) => n + 1)}
        />
        <Row
          title="Copy diagnostics"
          busy={!status}
          leads={false}
          open={async () => {
            try {
              await navigator.clipboard.writeText(summary);
              setCopy("Copied");
            } catch {
              setCopy("Could not copy diagnostics");
            }
          }}
        />
      </Group>
    </Page>
  );
}
