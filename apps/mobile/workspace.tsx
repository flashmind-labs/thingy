import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronLeft } from "lucide-react";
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
import type { Model } from "./settings";

import { HostsPerModel } from "../desktop/src/settings/providers-view.tsx";
import type { RoutedModels } from "../desktop/src/settings/providers-state.ts";
import { SecretsView } from "../desktop/src/settings/secrets-view.tsx";
import type { Secret } from "../desktop/src/settings/secrets-state.ts";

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
export type Page =
  | "Providers"
  | "Secrets"
  | "Profile"
  | "Dashboards"
  | "Preferences"
  | "Models"
  | "Usage"
  | "Devices"
  | "Diagnostics"
  | "Memory connections"
  | "Grants";
type Work = { run: (fn: () => Promise<void>) => Promise<void>; busy: boolean };
type Props = Work & {
  providers: ReactNode;
  page: Page;
  exit: () => void;
  open: (id: string | null, title: string, text: string) => Promise<void>;
};
export function call<T>(cmd: string, request: object = {}) {
  return invoke<T>(cmd, { request });
}

export function Data<T>({
  cmd,
  render,
}: {
  cmd: string;
  render: (data: T, refresh: () => void) => ReactNode;
}) {
  const [state, set] = useState<{ data: T } | { error: string } | null>(null);
  const [revision, tick] = useState(0);
  useEffect(() => {
    let active = true;
    call<T>(cmd).then(
      (data) => {
        if (active) set({ data });
      },
      (e) => {
        if (active) set({ error: String(e) });
      },
    );
    return () => {
      active = false;
    };
  }, [cmd, revision]);
  const refresh = () => tick((n) => n + 1);
  if (!state) return <p role="status">Loading…</p>;
  if ("error" in state)
    return (
      <p role="alert">
        {state.error}{" "}
        <button className="dbtn" onClick={refresh}>
          Retry
        </button>
      </p>
    );
  return render(state.data, refresh);
}

export function Confirm({
  label,
  onConfirm,
}: {
  label: string;
  onConfirm: () => void;
}) {
  const [asked, ask] = useState(false);
  return asked ? (
    <div className="actions">
      <button type="button" onClick={() => ask(false)}>
        Cancel
      </button>
      <button
        type="button"
        onClick={() => {
          ask(false);
          onConfirm();
        }}
      >
        Confirm {label.toLowerCase()}
      </button>
    </div>
  ) : (
    <button className="dbtn" type="button" onClick={() => ask(true)}>
      {label}
    </button>
  );
}

/// A saved dashboard: a tap opens it, holding it offers to delete it.
function DashboardCard({
  dashboard,
  onOpen,
  onDelete,
}: {
  dashboard: Dashboard;
  onOpen: () => void;
  onDelete: () => void;
}) {
  const [held, hold] = useState(false);
  return (
    <article className="dashboard-card">
      <button
        type="button"
        onClick={() => (held ? hold(false) : onOpen())}
        onContextMenu={(event) => {
          event.preventDefault();
          hold(true);
        }}
      >
        <strong>{dashboard.title}</strong>
        {dashboard.description && <span>{dashboard.description}</span>}
      </button>
      {held && (
        <div className="actions">
          <button type="button" onClick={() => hold(false)}>
            Cancel
          </button>
          <button
            type="button"
            onClick={() => {
              hold(false);
              onDelete();
            }}
          >
            Delete dashboard
          </button>
        </div>
      )}
    </article>
  );
}

function Profile({ run, busy, open }: Props) {
  const [tab, select] = useState<ProfileTab>("you"),
    [search, find] = useState(""),
    [person, choose] = useState<string | null>(null);
  const [data, set] = useState<DesktopUserProfile | null>(null);
  const [error, fail] = useState("");
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  async function load() {
    const p = await call<DesktopUserProfile>("profile");
    set({ ...p, system_timezone: zone, timezone_manual: p.timezone !== zone });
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

function Models({ run }: Work) {
  return (
    <Data<Owner>
      cmd="owner_models"
      render={(owner, refresh) => (
        <Data<{ models: Model[]; decision_models: Model[] }>
          cmd="models"
          render={(catalog) => (
            <>
              {owner.jobs.map(({ job, setting }) => (
                <article key={job} className="extra-card">
                  <h3>{job.replaceAll("_", " ")}</h3>
                  <label>
                    Model
                    <select
                      disabled={!owner.can_change}
                      value={setting.picked ? setting.model : ""}
                      onChange={(e) => {
                        const model = e.target.value || null;
                        void run(async () => {
                          await call("set_model", { kind: job, model });
                          refresh();
                        });
                      }}
                    >
                      <option value="">
                        Default · {setting.picked ? "Inherit" : setting.model}
                      </option>
                      {(job === "decisions"
                        ? catalog.decision_models
                        : catalog.models
                      ).map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  {job !== "decisions" && (
                    <label>
                      Thinking
                      <select
                        disabled={!owner.can_change}
                        value={setting.thinking ?? ""}
                        onChange={(e) => {
                          const thinking = e.target.value || null;
                          void run(async () => {
                            await call("set_thinking", { kind: job, thinking });
                            refresh();
                          });
                        }}
                      >
                        <option value="">Default</option>
                        {THINKING_PICKS.map((l) => (
                          <option key={l.pick} value={l.pick}>
                            {l.label}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}
                </article>
              ))}
            </>
          )}
        />
      )}
    />
  );
}

/// Whether `dashboard` is a web page this phone can show. iOS keeps the notice in `source`.
const opensPage = (dashboard: Dashboard) =>
  dashboard.format === "html" && /Android/.test(navigator.userAgent);

/// Shows the page of `dashboard` over the app, in the app's colors.
function openPage({ id, title }: Dashboard) {
  const style = getComputedStyle(document.documentElement);
  const tokens = Object.fromEntries(
    THEME_TOKENS.map((name) => [
      name,
      style.getPropertyValue(`--${name}`).trim(),
    ]),
  );
  const theme = { dark: style.colorScheme === "dark", tokens };
  return invoke<void>("open_dashboard_page", { id, title, theme });
}

function SettingsPage(p: Props & { select: (page: Page) => void }) {
  const { run, page } = p;
  const [query, filter] = useState("");
  const [dashboard, show] = useState<Dashboard | null>(null);
  function remove(cmd: string, id: string, refresh: () => void) {
    void run(async () => {
      await call(cmd, { id });
      refresh();
    });
  }
  switch (page) {
    case "Providers":
      return (
        <Data<RoutedModels>
          cmd="routed_models"
          render={(routed) => <HostsPerModel routed={routed} />}
        />
      );
    case "Secrets":
      return (
        <Data<Omit<Secret, "always">[]>
          cmd="secrets_list"
          render={(initial) => (
            <Data<Allow[]>
              cmd="secret_allows"
              render={(allows) => <Secrets initial={initial} allows={allows} />}
            />
          )}
        />
      );
    case "Profile":
      return <Profile {...p} />;
    case "Models":
      return (
        <>
          {p.providers}
          <Models {...p} />
        </>
      );
    case "Diagnostics":
      return <Diagnostics />;
    case "Devices":
      return (
        <Data<Devices[]>
          cmd="devices"
          render={(devices, refresh) => (
            <>
              {devices.map((d) => (
                <article key={d.id}>
                  <h3>{d.name}</h3>
                  {d.this_device ? (
                    "This device"
                  ) : d.primary ? (
                    "Primary"
                  ) : (
                    <Confirm
                      label="Unlink device"
                      onConfirm={() => remove("remove_device", d.id, refresh)}
                    />
                  )}
                </article>
              ))}
              <button className="dbtn" onClick={refresh}>
                Check connection
              </button>
            </>
          )}
        />
      );
    case "Usage":
      return (
        <>
          <Data<Balance>
            cmd="credits"
            render={(b) => (
              <article>
                <h3>Credits</h3>
                <p>Remaining {money(b.remaining)}</p>
                <p>Used {money(b.used)}</p>
              </article>
            )}
          />
          <Data<Totals>
            cmd="usage"
            render={(u) => (
              <article>
                <h3>Spending</h3>
                {Object.entries(u.account).map(([period, n]) => (
                  <p key={period}>
                    {period} · {money(n)}
                  </p>
                ))}
              </article>
            )}
          />
        </>
      );
    case "Grants":
      return (
        <Data<Grant[]>
          cmd="grants"
          render={(rows, refresh) =>
            rows.length ? (
              rows.map((g) => (
                <article key={g.id}>
                  <h3>{g.routine}</h3>
                  <p>
                    {g.app} · {g.action}
                  </p>
                  {g.fields.map((f, i) => (
                    <p key={i}>
                      {f.label} · {f.value}
                    </p>
                  ))}
                  <Confirm
                    label="Revoke grant"
                    onConfirm={() => remove("revoke", g.id, refresh)}
                  />
                </article>
              ))
            ) : (
              <p>No grants yet.</p>
            )
          }
        />
      );
    case "Dashboards": {
      if (dashboard) {
        const d = dashboard;
        const open = (text: string) =>
          void run(() => p.open(d.chat_id, d.title, text));
        return (
          <>
            <div className="actions">
              <button onClick={() => show(null)}>All dashboards</button>
              <button onClick={() => open("")}>Open chat</button>
            </div>
            <h2>{d.title}</h2>
            {opensPage(d) ? (
              <button onClick={() => void run(() => openPage(d))}>
                Open page
              </button>
            ) : (
              <OpenUiBlock
                source={d.source}
                streaming={false}
                onAction={(text) =>
                  open(
                    '[Dashboard "' + d.title + '" (id: ' + d.id + ")] " + text,
                  )
                }
              />
            )}
          </>
        );
      }
      return (
        <Data<Dashboard[]>
          cmd="dashboards"
          render={(rows, refresh) =>
            rows.length ? (
              rows.map((d) => (
                <DashboardCard
                  key={d.id}
                  dashboard={d}
                  onOpen={() => {
                    show(d);
                    if (opensPage(d)) void run(() => openPage(d));
                  }}
                  onDelete={() => remove("delete_dashboard", d.id, refresh)}
                />
              ))
            ) : (
              <p>Ask Thingy in chat to create a dashboard.</p>
            )
          }
        />
      );
    }
    case "Memory connections":
      return (
        <Data<Link[]>
          cmd="graph"
          render={(rows, refresh) => (
            <div className="extra-card">
              <input
                type="search"
                placeholder="Find a connection"
                value={query}
                onChange={(e) => filter(e.target.value)}
              />
              {rows
                .filter(
                  (l) =>
                    l.subject &&
                    l.object &&
                    [l.subject.name, l.predicate, l.object.name]
                      .join(" ")
                      .toLowerCase()
                      .includes(query.toLowerCase()),
                )
                .map((l) => (
                  <article key={l.id}>
                    <button onClick={() => filter(l.subject?.name ?? "")}>
                      {l.subject?.name}
                    </button>{" "}
                    {l.predicate}{" "}
                    <button onClick={() => filter(l.object?.name ?? "")}>
                      {l.object?.name}
                    </button>
                  </article>
                ))}
              <button onClick={refresh}>Refresh</button>
            </div>
          )}
        />
      );
    case "Preferences":
      return (
        <>
          <article className="extra-card">
            <label>
              Appearance
              <select
                defaultValue={localStorage.getItem("appearance") ?? "system"}
                onChange={(e) => {
                  localStorage.setItem("appearance", e.target.value);
                  window.dispatchEvent(new Event("appearance"));
                }}
              >
                <option value="system">System</option>
                <option value="dark">Dark</option>
                <option value="light">Light</option>
              </select>
            </label>
            <label>
              Tool details
              <select
                defaultValue={localStorage.getItem("details") ?? "auto"}
                onChange={(e) =>
                  e.target.value === "auto"
                    ? localStorage.removeItem("details")
                    : localStorage.setItem("details", e.target.value)
                }
              >
                <option value="auto">Automatic</option>
                <option value="simple">Collapsed</option>
                <option value="full">Expanded</option>
              </select>
            </label>
            <label>
              <input
                type="checkbox"
                defaultChecked={localStorage.getItem("notify") !== "off"}
                onChange={(e) =>
                  localStorage.setItem(
                    "notify",
                    e.target.checked ? "on" : "off",
                  )
                }
              />{" "}
              Notify me about other chats
            </label>
          </article>
          <div className="page-links">
            {(
              [
                "Models",
                "Providers",
                "Secrets",
                "Usage",
                "Devices",
                "Diagnostics",
                "Grants",
                "Memory connections",
              ] as const
            ).map((name) => (
              <button
                className="dbtn"
                key={name}
                onClick={() => p.select(name)}
              >
                {name}
              </button>
            ))}
          </div>
        </>
      );
  }
}

export function Workspace(p: Props) {
  const [page, select] = useState(p.page);
  return (
    <>
      <header className="settings-title">
        <button
          disabled={p.busy}
          onClick={() => (page === p.page ? p.exit() : select(p.page))}
        >
          <ChevronLeft />
          Back
        </button>
        <h1>{page}</h1>
      </header>
      <section
        className={page === "Profile" ? "profile-host" : "mobile-settings"}
      >
        <SettingsPage {...p} page={page} select={select} key={page} />
      </section>
    </>
  );
}

function Diagnostics() {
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
    <article className="extra-card">
      <h3>Connection check</h3>
      <pre>{summary}</pre>
      <p role="status">{status ? copy : "Checking…"}</p>
      <div className="actions">
        <button disabled={!status} onClick={() => check((n) => n + 1)}>
          Check again
        </button>
        <button
          disabled={!status}
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(summary);
              setCopy("Copied");
            } catch {
              setCopy("Could not copy diagnostics");
            }
          }}
        >
          Copy diagnostics
        </button>
      </div>
    </article>
  );
}
