import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { call, Confirm, Data } from "./workspace";
import type { App, Server } from "./settings";

type Change = (action: () => Promise<unknown>) => void;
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
async function authorize(url: string | null) {
  if (!url) return;
  if (new URL(url).protocol !== "https:")
    throw Error("Sign-in requires HTTPS.");
  await openUrl(url);
}
function Permissions({
  tools,
  slug,
  change,
}: {
  tools: Tools;
  slug: string;
  change: Change;
}) {
  const levels = ["ask", "allow", "read"] as const;
  const [level, setLevel] = useState<string>(levels[tools.level[0]]);
  const [allowed, setAllowed] = useState(
    tools.tools.filter((t) => t.allowed && t.kind[0] !== 0).map((t) => t.tool),
  );
  return (
    <div className="extra-card">
      <h3>Tool permissions</h3>
      <select
        aria-label="Permission level"
        value={level}
        onChange={(e) => setLevel(e.target.value)}
      >
        <option value="read">Read only</option>
        <option value="ask">Ask before acting</option>
        <option value="allow">Always allow</option>
      </select>
      {level === "allow" && (
        <p>Thingy can send, change and delete without asking.</p>
      )}
      {level === "ask" && (
        <>
          <p>Skip confirmation for selected actions</p>
          {tools.tools
            .filter((t) => t.kind[0] !== 0)
            .map((t) => (
              <label key={t.tool}>
                <input
                  type="checkbox"
                  checked={allowed.includes(t.tool)}
                  onChange={(e) =>
                    setAllowed(
                      e.target.checked
                        ? [...allowed, t.tool]
                        : allowed.filter((x) => x !== t.tool),
                    )
                  }
                />
                {t.label}
              </label>
            ))}
        </>
      )}
      <Confirm
        label="Save permissions"
        onConfirm={() =>
          change(() => invoke("save_permissions", { slug, level, allowed }))
        }
      />
    </div>
  );
}

export function Service({
  item,
  change,
  children,
}: {
  item: App | Server;
  change: Change;
  children: React.ReactNode;
}) {
  const [open, show] = useState(false);
  const [tools, update] = useState<Tools | null>(null),
    [accounts, list] = useState<Account[]>([]),
    [error, fail] = useState("");
  const app = "slug" in item;
  const slug = app ? item.slug : item.id;
  const [signingIn, setSigningIn] = useState(false);
  const fastmail = app && item.kind?.[0] === 1;
  function signIn(add: boolean) {
    if (signingIn) return;
    setSigningIn(true);
    change(() =>
      invoke("connect_fastmail", { add }).finally(() => setSigningIn(false)),
    );
  }
  useEffect(() => {
    if (!open || !item.connected) return;
    let active = true;
    call<Tools>("permissions", { slug }).then(
      (t) => {
        if (active) update(t);
      },
      (e) => {
        if (active) fail(String(e));
      },
    );
    if (app && item.kind?.[0] === 1)
      call<Account[]>("accounts", { slug }).then(
        (a) => {
          if (active) list(a);
        },
        (e) => {
          if (active) fail(String(e));
        },
      );
    return () => {
      active = false;
    };
  }, [open, slug, item]);
  return (
    <details onToggle={(e) => show(e.currentTarget.open)}>
      <summary>{children}</summary>
      {item.connected ? (
        <>
          {tools && <Permissions slug={slug} tools={tools} change={change} />}
          {accounts.map((a) => (
            <div key={a.id}>
              {a.address}
              <Confirm
                label="Remove account"
                onConfirm={() =>
                  change(() => call("remove_account", { slug, id: a.id }))
                }
              />
            </div>
          ))}
          {fastmail && (
            <button
              className="dbtn"
              disabled={signingIn}
              onClick={() => signIn(true)}
            >
              {signingIn ? "Waiting for Fastmail…" : "Add account"}
            </button>
          )}
          {app && (
            <Confirm
              label="Disconnect"
              onConfirm={() => change(() => call("disconnect_app", { slug }))}
            />
          )}
        </>
      ) : fastmail ? (
        <button
          className="dbtn"
          disabled={signingIn}
          onClick={() => signIn(false)}
        >
          {signingIn ? "Waiting for Fastmail…" : "Connect Fastmail"}
        </button>
      ) : app && !item.configured ? (
        <p>This app needs server setup.</p>
      ) : (
        <button
          className="dbtn"
          onClick={() =>
            change(async () =>
              authorize(
                app
                  ? (await call<{ url: string }>("connect_app", { slug })).url
                  : (
                      await call<{ auth_url: string | null }>(
                        "connect_server",
                        { id: slug },
                      )
                    ).auth_url,
              ),
            )
          }
        >
          Connect
        </button>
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
            <input
              name="name"
              aria-label="Server name"
              required
              defaultValue={item.name}
            />
            <button className="dbtn">Rename</button>
          </form>
          <Confirm
            label="Remove server"
            onConfirm={() => change(() => call("remove_server", { id: slug }))}
          />
        </>
      )}
      {error && <p role="alert">{error}</p>}
    </details>
  );
}

export function AddService({ change }: { change: Change }) {
  const [matches, show] = useState<App[]>([]);
  return (
    <>
      <details>
        <summary>Find apps</summary>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const query = new FormData(e.currentTarget).get("query");
            change(async () =>
              show(await call<App[]>("search_apps", { query })),
            );
          }}
        >
          <input name="query" placeholder="App name" required />
          <button className="dbtn">Search</button>
        </form>
        {matches.map((item) => (
          <Service key={item.slug} item={item} change={change}>
            {item.name}
          </Service>
        ))}
      </details>
      <details>
        <summary>Add MCP server</summary>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const data = new FormData(e.currentTarget);
            e.currentTarget.reset();
            change(async () => {
              const url = String(data.get("url"));
              if (new URL(url).protocol !== "https:")
                throw Error("Use an HTTPS server address.");
              const result = await call<{ auth_url: string | null }>(
                "add_server",
                {
                  name: data.get("name"),
                  url,
                  token: data.get("token") || null,
                },
              );
              await authorize(result.auth_url);
            });
          }}
        >
          <input name="name" placeholder="Server name" required />
          <input name="url" type="url" placeholder="HTTPS address" required />
          <input
            type="password"
            autoComplete="off"
            name="token"
            placeholder="Optional bearer token"
          />
          <button className="dbtn">Add server</button>
        </form>
      </details>
    </>
  );
}

type Improvement = {
  id: string;
  status: string;
  total: number;
  relations: number;
};
type Version = { memory_id: string; content: string; reason: string | null };
export function MemoryActions({ id, change }: { id: string; change: Change }) {
  const [history, show] = useState(false);
  return (
    <>
      <button className="dbtn" onClick={() => show(!history)}>
        History
      </button>
      {history && (
        <Data<Version[]>
          cmd="memory_history"
          render={(items) =>
            items
              .filter((v) => v.memory_id === id)
              .map((v, i) => (
                <article key={i}>
                  {v.content}
                  <small>{v.reason}</small>
                </article>
              ))
          }
        />
      )}
      <Confirm
        label="Improve memory"
        onConfirm={() =>
          change(() => call("improve", { ids: [id], sources: false }))
        }
      />
      <Data<Improvement[]>
        cmd="improvements"
        render={(items, refresh) => (
          <>
            {items?.slice(0, 3).map((i) => (
              <article key={i.id}>
                Memory review · {i.status} · {i.relations} connections{" "}
                {["running", "paused", "queued"].includes(i.status) && (
                  <button
                    className="dbtn"
                    onClick={() =>
                      change(async () => {
                        await call("pause_improvement", {
                          id: i.id,
                          paused: i.status !== "paused",
                        });
                        refresh();
                      })
                    }
                  >
                    {i.status === "paused" ? "Resume" : "Pause"}
                  </button>
                )}
              </article>
            ))}
          </>
        )}
      />
    </>
  );
}
