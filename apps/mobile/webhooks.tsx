import { useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Copy, MessageCircle, Plus, Trash2, Webhook } from "lucide-react";
import { call, Loaded, useRead, type ListScreen } from "./read";
import { Confirm, Empty, Field, Group, Page, Pick, Row, Switch } from "./ui";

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
type View = { kind: "list" } | { kind: "new" } | { kind: "hook"; id: string };

export function Webhooks(p: ListScreen) {
  const [view, show] = useState<View>({ kind: "list" });
  const list = useRead(async () => {
    const { webhooks } = await invoke<{ webhooks: Hook[] }>("webhooks");
    return webhooks;
  });
  const open =
    view.kind === "hook"
      ? (list.data?.find((h) => h.id === view.id) ?? null)
      : null;
  function change(action: () => Promise<unknown>, done = () => {}) {
    void p.run(async () => {
      await action();
      await list.reload();
      done();
    });
  }
  if (view.kind === "new" || open)
    return (
      <Editor
        {...p}
        key={open?.id ?? "new"}
        hook={open}
        back={() => show({ kind: "list" })}
        change={change}
      />
    );
  const add = () => show({ kind: "new" });
  return (
    <Page
      title="Webhooks"
      back={p.back}
      busy={p.busy}
      action={
        <button aria-label="New webhook" onClick={add}>
          <Plus size={24} />
        </button>
      }
    >
      <Loaded from={list}>
        {(hooks) =>
          hooks.length ? (
            <Group>
              {hooks.map((h) => (
                <Row
                  key={h.id}
                  title={h.name}
                  detail={h.prompt ?? ""}
                  busy={p.busy}
                  open={() => show({ kind: "hook", id: h.id })}
                  end={
                    <Switch
                      label={h.name + " on"}
                      on={h.enabled}
                      busy={p.busy}
                      change={() =>
                        change(() =>
                          invoke("enable_webhook", {
                            id: h.id,
                            enabled: !h.enabled,
                          }),
                        )
                      }
                    />
                  }
                />
              ))}
            </Group>
          ) : (
            <Empty title="No webhooks yet" icon={<Webhook size={40} />}>
              <p>Let another service start Thingy when something happens.</p>
              <button className="dbtn pri" onClick={add}>
                <Plus size={19} />
                New webhook
              </button>
            </Empty>
          )
        }
      </Loaded>
    </Page>
  );
}

function Editor({
  hook,
  change,
  ...p
}: ListScreen & {
  hook: Hook | null;
  change: (action: () => Promise<unknown>, done?: () => void) => void;
}) {
  const [bot, run] = useState(hook?.bot_id ?? "");
  const [copied, setCopied] = useState("");
  function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    const fields = {
      name: data.get("name"),
      prompt: data.get("prompt") || null,
      bot_id: bot || null,
      secret: data.get("secret") || null,
    };
    change(
      () =>
        hook
          ? call("update_hook", {
              ...fields,
              id: hook.id,
              clear_prompt: !fields.prompt,
              clear_bot: !fields.bot_id,
            })
          : call("create_hook", fields),
      p.back,
    );
  }
  async function copy(url: string) {
    try {
      await navigator.clipboard.writeText(url);
      setCopied("Copied");
    } catch {
      setCopied("Could not copy");
    }
  }
  return (
    <Page
      title={hook ? "Edit webhook" : "New webhook"}
      back={p.back}
      busy={p.busy}
      footer={
        <button className="dbtn pri" form="webhook" disabled={p.busy}>
          Save webhook
        </button>
      }
    >
      {hook && (
        <Group>
          <Row
            title={copied || "Copy address"}
            detail={hook.url}
            icon={<Copy size={20} />}
            leads={false}
            open={() => void copy(hook.url)}
          />
        </Group>
      )}
      <form id="webhook" onSubmit={save}>
        <Field label="Name">
          <input name="name" defaultValue={hook?.name ?? ""} required />
        </Field>
        <Field label="Instructions">
          <textarea name="prompt" defaultValue={hook?.prompt ?? ""} />
        </Field>
        <Field label={hook?.has_secret ? "Replace secret" : "Secret"}>
          <input
            name="secret"
            type="password"
            autoComplete="off"
            required={!hook}
          />
        </Field>
        <Group>
          <Pick
            label="Run as"
            value={bot}
            options={[
              ["", "Thingy"],
              ...p.bots.map((b) => [b.id, b.name] as const),
            ]}
            change={run}
          />
        </Group>
      </form>
      {hook && (
        <Group>
          {hook.chat_id && (
            <Row
              title="Open chat"
              icon={<MessageCircle size={20} />}
              busy={p.busy}
              open={() =>
                void p.run(async () => {
                  if (hook.chat_id)
                    await p.openChat(hook.chat_id, hook.name, hook.bot_id);
                })
              }
            />
          )}
          <Confirm
            label="Delete webhook"
            text="Its address stops working."
            icon={<Trash2 size={20} />}
            danger
            busy={p.busy}
            confirm={() =>
              change(() => call("delete_hook", { id: hook.id }), p.back)
            }
          />
        </Group>
      )}
    </Page>
  );
}
