import { useEffect, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Plus, RefreshCw, Search, Trash2, Unplug } from "lucide-react";
import { call, Loaded, useRead, type Read, type Screen } from "./read";
import { ServiceIcon, type App, type Server } from "./service-icon";
import { Check, Confirm, Field, Group, Page, Pick, Row } from "./ui";

type Service = App | Server;
type Change = (action: () => Promise<unknown>, done?: () => void) => void;
type Tools = {
  level: [0 | 1 | 2];
  tools: {
    tool: string;
    label: string;
    kind: [0 | 1 | 2 | 3];
    allowed: boolean;
  }[];
};
type Account = { id: string; address: string | null };
type TelegramStep =
  | { kind: "code"; account_id: string; phone: string }
  | { kind: "password"; account_id: string; hint: string | null }
  | { kind: "connected"; account: Account };
type TelegramLogin = {
  stage: "phone" | "code" | "password";
  add: boolean;
  accountId: string | null;
  phone: string;
  hint: string | null;
};
type View = { kind: "list" } | { kind: "add" } | { kind: "open"; id: string };

const idOf = (item: Service) => ("slug" in item ? item.slug : item.id);
async function authorize(url: string | null) {
  if (!url) return;
  if (new URL(url).protocol !== "https:")
    throw Error("Sign-in requires HTTPS.");
  await openUrl(url);
}

export function Services(p: Screen) {
  const [view, show] = useState<View>({ kind: "list" });
  const [found, find] = useState<App[] | null>(null);
  const list = useRead(async () => {
    const [apps, servers] = await Promise.all([
      invoke<App[]>("apps"),
      invoke<Server[]>("mcps"),
    ]);
    return { apps, servers };
  });
  const change: Change = (action, done = () => {}) =>
    void p.run(async () => {
      await action();
      await list.reload();
      done();
    });
  const toList = () => show({ kind: "list" });
  if (view.kind === "open") {
    const item = [
      ...(list.data?.apps ?? []),
      ...(list.data?.servers ?? []),
      ...(found ?? []),
    ].find((s) => idOf(s) === view.id);
    if (item)
      return (
        <ServicePage
          {...p}
          key={view.id}
          item={item}
          back={toList}
          change={change}
        />
      );
  }
  if (view.kind === "add")
    return (
      <Add
        {...p}
        back={toList}
        change={change}
        found={found}
        find={find}
        open={(id) => show({ kind: "open", id })}
      />
    );
  return (
    <Page
      title="Apps"
      back={p.back}
      busy={p.busy}
      action={
        <>
          <button
            aria-label="Refresh connections"
            onClick={() => void p.run(list.reload)}
          >
            <RefreshCw size={20} />
          </button>
          <button aria-label="Add app" onClick={() => show({ kind: "add" })}>
            <Plus size={24} />
          </button>
        </>
      }
    >
      <Loaded from={list}>
        {({ apps, servers }) => (
          <>
            {(
              [
                ["Connected apps", apps],
                ["MCP servers", servers],
              ] as const
            ).map(([label, rows]) => (
              <Group key={label} label={label}>
                {rows.length ? (
                  rows.map((item: Service) => (
                    <ServiceRow
                      key={idOf(item)}
                      item={item}
                      open={() => show({ kind: "open", id: idOf(item) })}
                    />
                  ))
                ) : (
                  <Row title="None yet" />
                )}
              </Group>
            ))}
          </>
        )}
      </Loaded>
    </Page>
  );
}

function ServiceRow({ item, open }: { item: Service; open: () => void }) {
  return (
    <Row
      title={item.name}
      detail={item.connected ? "" : "Not connected"}
      icon={<ServiceIcon item={item} />}
      open={open}
    />
  );
}

function ServicePage({
  item,
  change,
  ...p
}: Screen & { item: Service; change: Change }) {
  const app = "slug" in item;
  const slug = idOf(item);
  const fastmail = app && item.kind?.[0] === 1;
  const telegram = app && item.kind?.[0] === 2;
  const [signingIn, setSigningIn] = useState(false);
  const [tgLogin, setTgLogin] = useState<TelegramLogin | null>(null);
  function signIn(add: boolean) {
    if (signingIn) return;
    setSigningIn(true);
    change(() =>
      invoke("connect_fastmail", { add }).finally(() => setSigningIn(false)),
    );
  }
  function startTelegram(add: boolean) {
    setTgLogin({ stage: "phone", add, accountId: null, phone: "", hint: null });
  }
  function submitTelegram(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (!tgLogin) return;
    const data = new FormData(e.currentTarget);
    const apply = (step: TelegramStep) => {
      if (step.kind === "code") {
        setTgLogin({
          ...tgLogin,
          stage: "code",
          accountId: step.account_id,
          phone: step.phone,
        });
      } else if (step.kind === "password") {
        setTgLogin({
          ...tgLogin,
          stage: "password",
          accountId: step.account_id,
          hint: step.hint,
        });
      } else {
        setTgLogin(null);
      }
    };
    if (tgLogin.stage === "phone") {
      const phone = String(data.get("phone") ?? "").trim();
      void p.run(async () =>
        apply(
          await call<TelegramStep>("start_telegram_auth", {
            phone,
            add: tgLogin.add,
          }),
        ),
      );
    } else if (tgLogin.stage === "code" && tgLogin.accountId) {
      const code = String(data.get("code") ?? "").trim();
      const account_id = tgLogin.accountId;
      change(async () =>
        apply(
          await call<TelegramStep>("submit_telegram_code", {
            account_id,
            code,
          }),
        ),
      );
    } else if (tgLogin.stage === "password" && tgLogin.accountId) {
      const password = String(data.get("password") ?? "");
      const account_id = tgLogin.accountId;
      change(async () =>
        apply(
          await call<TelegramStep>("submit_telegram_password", {
            account_id,
            password,
          }),
        ),
      );
    }
  }
  const connect = () =>
    change(async () =>
      authorize(
        app
          ? (await call<{ url: string }>("connect_app", { slug })).url
          : (
              await call<{ auth_url: string | null }>("connect_server", {
                id: slug,
              })
            ).auth_url,
      ),
    );
  return (
    <Page title={item.name} back={p.back} busy={p.busy}>
      <div className="service-head">
        <ServiceIcon item={item} />
        <p>
          {item.connected
            ? "Connected"
            : app && !item.configured
              ? "This app needs server setup."
              : "Not connected"}
        </p>
        {!item.connected && (!app || item.configured) && !tgLogin && (
          <button
            className="dbtn pri"
            disabled={p.busy || signingIn}
            onClick={() =>
              fastmail
                ? signIn(false)
                : telegram
                  ? startTelegram(false)
                  : connect()
            }
          >
            {fastmail
              ? signingIn
                ? "Waiting for Fastmail…"
                : "Connect Fastmail"
              : telegram
                ? "Connect Telegram"
                : "Connect"}
          </button>
        )}
      </div>
      {tgLogin && (
        <form onSubmit={submitTelegram} className="add-server">
          {tgLogin.stage === "phone" && (
            <Field label="Phone number" hint="International format, e.g. +15550001111.">
              <input name="phone" type="tel" autoComplete="tel" required />
            </Field>
          )}
          {tgLogin.stage === "code" && (
            <Field label={`Login code sent to ${tgLogin.phone}`}>
              <input name="code" inputMode="numeric" autoComplete="one-time-code" required />
            </Field>
          )}
          {tgLogin.stage === "password" && (
            <Field
              label="Two-factor password"
              hint={tgLogin.hint ? `Hint: ${tgLogin.hint}` : undefined}
            >
              <input name="password" type="password" autoComplete="current-password" required />
            </Field>
          )}
          <button className="dbtn pri wide" disabled={p.busy}>
            {tgLogin.stage === "phone" ? "Send code" : "Sign in"}
          </button>
          <button
            type="button"
            className="dbtn wide"
            disabled={p.busy}
            onClick={() => setTgLogin(null)}
          >
            Cancel
          </button>
        </form>
      )}
      {item.connected && (
        <Connected
          key={String(item.connected)}
          item={item}
          slug={slug}
          busy={p.busy}
          change={change}
          add={
            fastmail
              ? {
                  label: signingIn ? "Waiting for Fastmail…" : "Add account",
                  start: () => signIn(true),
                }
              : telegram
                ? {
                    label: "Add account",
                    start: () => startTelegram(true),
                  }
                : null
          }
        />
      )}
      {!app && (
        <>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const name = new FormData(e.currentTarget).get("name");
              change(() => call("rename_server", { id: slug, name }));
            }}
          >
            <Field label="Server name">
              <input name="name" required defaultValue={item.name} />
            </Field>
            <button className="dbtn wide" disabled={p.busy}>
              Rename
            </button>
          </form>
        </>
      )}
      {(!app || item.connected) && (
        <Group>
          <Confirm
            label={app ? "Disconnect" : "Remove server"}
            text="Thingy can no longer use it."
            icon={app ? <Unplug size={20} /> : <Trash2 size={20} />}
            danger
            busy={p.busy}
            confirm={() =>
              change(
                () =>
                  app
                    ? call("disconnect_app", { slug })
                    : call("remove_server", { id: slug }),
                p.back,
              )
            }
          />
        </Group>
      )}
    </Page>
  );
}

/// What a connected app may do, and its accounts when it has several.
function Connected({
  item,
  slug,
  busy,
  change,
  add,
}: {
  item: Service;
  slug: string;
  busy: boolean;
  change: Change;
  add: { label: string; start: () => void } | null;
}) {
  const tools = useRead(() => call<Tools>("permissions", { slug }));
  const accounts = useRead(async () =>
    add ? call<Account[]>("accounts", { slug }) : [],
  );
  // An account added or removed shows once the app is read again.
  useEffect(() => void accounts.reload(), [item]);
  return (
    <>
      {add && (
        <Accounts from={accounts} slug={slug} busy={busy} change={change}>
          <Row title={add.label} busy={busy} leads={false} open={add.start} />
        </Accounts>
      )}
      <Loaded from={tools}>
        {(data) => (
          <Permissions tools={data} slug={slug} busy={busy} change={change} />
        )}
      </Loaded>
    </>
  );
}

function Accounts({
  from,
  slug,
  busy,
  change,
  children,
}: {
  from: Read<Account[]>;
  slug: string;
  busy: boolean;
  change: Change;
  children: React.ReactNode;
}) {
  return (
    <Group label="Accounts">
      {from.data?.map((a) => (
        <Row
          key={a.id}
          title={a.address ?? "Account"}
          end={
            <RemoveAccount
              busy={busy}
              confirm={() =>
                change(() => call("remove_account", { slug, id: a.id }))
              }
            />
          }
        />
      ))}
      {children}
    </Group>
  );
}

function RemoveAccount({
  busy,
  confirm,
}: {
  busy: boolean;
  confirm: () => void;
}) {
  const [asked, ask] = useState(false);
  return (
    <>
      <button
        className="row-end"
        aria-label={asked ? "Confirm remove account" : "Remove account"}
        disabled={busy}
        onClick={() => (asked ? confirm() : ask(true))}
      >
        {asked ? "Remove?" : <Trash2 size={18} />}
      </button>
    </>
  );
}

const levels = ["ask", "allow", "read"] as const;
const levelNotes: Record<(typeof levels)[number], string> = {
  ask: "Thingy asks before it sends, changes or deletes something.",
  allow: "Thingy can send, change and delete without asking.",
  read: "Thingy can read, and nothing else.",
};
function Permissions({
  tools,
  slug,
  busy,
  change,
}: {
  tools: Tools;
  slug: string;
  busy: boolean;
  change: Change;
}) {
  const [level, setLevel] = useState<(typeof levels)[number]>(
    levels[tools.level[0]],
  );
  const acting = tools.tools.filter((t) => t.kind[0] !== 0);
  const [allowed, setAllowed] = useState(
    acting.filter((t) => t.allowed).map((t) => t.tool),
  );
  return (
    <>
      <Group note={levelNotes[level]}>
        <Pick
          label="Permission"
          value={level}
          options={[
            ["read", "Read only"],
            ["ask", "Ask before acting"],
            ["allow", "Always allow"],
          ]}
          change={(value) => {
            const next = levels.find((l) => l === value);
            if (next) setLevel(next);
          }}
        />
      </Group>
      {level === "ask" && acting.length > 0 && (
        <Group label="Do these without asking">
          {acting.map((t) => (
            <Check
              key={t.tool}
              label={t.label}
              on={allowed.includes(t.tool)}
              change={(on) =>
                setAllowed(
                  on
                    ? [...allowed, t.tool]
                    : allowed.filter((x) => x !== t.tool),
                )
              }
            />
          ))}
        </Group>
      )}
      <button
        className="dbtn wide"
        disabled={busy}
        onClick={() =>
          change(() => invoke("save_permissions", { slug, level, allowed }))
        }
      >
        Save permissions
      </button>
    </>
  );
}

function Add({
  found,
  find,
  open,
  change,
  ...p
}: Screen & {
  found: App[] | null;
  find: (apps: App[]) => void;
  open: (id: string) => void;
  change: Change;
}) {
  function search(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const query = new FormData(e.currentTarget).get("query");
    void p.run(async () =>
      find(await call<App[]>("search_apps", { query, telegram: true })),
    );
  }
  function add(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    change(async () => {
      const url = String(data.get("url"));
      if (new URL(url).protocol !== "https:")
        throw Error("Use an HTTPS server address.");
      const result = await call<{ auth_url: string | null }>("add_server", {
        name: data.get("name"),
        url,
        token: data.get("token") || null,
      });
      await authorize(result.auth_url);
    }, p.back);
  }
  return (
    <Page title="Add app" back={p.back} busy={p.busy}>
      <form onSubmit={search}>
        <label className="filter">
          <Search size={18} />
          <input
            name="query"
            type="search"
            enterKeyHint="search"
            placeholder="Find an app"
            aria-label="App name"
            required
          />
        </label>
      </form>
      {found && (
        <Group label="Apps">
          {found.length ? (
            found.map((a) => (
              <ServiceRow key={a.slug} item={a} open={() => open(a.slug)} />
            ))
          ) : (
            <Row title="No app by that name" />
          )}
        </Group>
      )}
      <form onSubmit={add} className="add-server">
        <h2>Or add an MCP server</h2>
        <Field label="Name">
          <input name="name" required />
        </Field>
        <Field label="Address">
          <input name="url" type="url" placeholder="https://" required />
        </Field>
        <Field label="Token" hint="Leave empty when the server has none.">
          <input type="password" autoComplete="off" name="token" />
        </Field>
        <button className="dbtn pri wide" disabled={p.busy}>
          Add server
        </button>
      </form>
    </Page>
  );
}
