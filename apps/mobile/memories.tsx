import { useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Brain,
  History,
  Pause,
  Play,
  Search,
  Sparkles,
  Trash2,
} from "lucide-react";
import { call, Loaded, useRead, type Screen } from "./read";
import { Confirm, Empty, Field, Group, Page, Row } from "./ui";

type Memory = { id: string; category: string; content: string };
const pageSize = 20;

export function Memories(p: Screen) {
  const [open, show] = useState<Memory | null>(null);
  const [query, search] = useState("");
  const [limit, setLimit] = useState(pageSize);
  const top = useRef<HTMLDivElement>(null);
  const list = useRead(() => invoke<Memory[]>("memories"));
  if (open)
    return (
      <Editor
        {...p}
        memory={open}
        back={() => show(null)}
        changed={list.reload}
      />
    );
  return (
    <Page title="Memories" back={p.back} busy={p.busy}>
      <Loaded from={list}>
        {(memories) => {
          const term = query.trim().toLowerCase();
          const found = memories.filter((m) =>
            m.content.toLowerCase().includes(term),
          );
          if (!memories.length)
            return (
              <Empty title="No memories yet" icon={<Brain size={40} />}>
                <p>Thingy keeps what it learns about you from your chats.</p>
              </Empty>
            );
          return (
            <>
              <label className="filter">
                <Search size={18} />
                <input
                  type="search"
                  value={query}
                  placeholder="Search memories"
                  onChange={(e) => {
                    search(e.target.value);
                    setLimit(pageSize);
                    top.current?.scrollIntoView({ block: "nearest" });
                  }}
                />
              </label>
              <div ref={top} />
              <Group
                label={
                  found.length + (found.length === 1 ? " memory" : " memories")
                }
              >
                {found.slice(0, limit).map((m) => (
                  <Row
                    key={m.id}
                    title={m.content}
                    detail={m.category}
                    open={() => show(m)}
                  />
                ))}
                {limit < found.length && (
                  <Row
                    title="Show more"
                    leads={false}
                    open={() => setLimit((n) => n + pageSize)}
                  />
                )}
              </Group>
            </>
          );
        }}
      </Loaded>
    </Page>
  );
}

type Version = { memory_id: string; content: string; reason: string | null };
type Improvement = { id: string; status: string; relations: number };

function Editor({
  memory: m,
  changed,
  ...p
}: Screen & { memory: Memory; changed: () => Promise<void> }) {
  const [history, look] = useState(false);
  const reviews = useRead(() => call<Improvement[]>("improvements"));
  return (
    <Page
      title="Edit memory"
      back={p.back}
      busy={p.busy}
      footer={
        <button className="dbtn pri" form="memory" disabled={p.busy}>
          Save memory
        </button>
      }
    >
      <form
        id="memory"
        onSubmit={(e) => {
          e.preventDefault();
          const content = String(
            new FormData(e.currentTarget).get("content"),
          ).trim();
          if (content)
            void p.run(async () => {
              await call("update_memory", { id: m.id, content });
              await changed();
              p.back();
            });
        }}
      >
        <Field label={m.category}>
          <textarea name="content" required rows={8} defaultValue={m.content} />
        </Field>
      </form>
      <Group>
        <Row
          title={history ? "Hide history" : "History"}
          icon={<History size={20} />}
          leads={false}
          open={() => look(!history)}
        />
        {history && <Versions id={m.id} />}
        <Confirm
          label="Improve memory"
          text="Thingy checks it against your other memories."
          icon={<Sparkles size={20} />}
          busy={p.busy}
          confirm={() =>
            void p.run(async () => {
              await call("improve", { ids: [m.id], sources: false });
              await reviews.reload();
            })
          }
        />
      </Group>
      {reviews.data && reviews.data.length > 0 && (
        <Group label="Latest reviews">
          {reviews.data.slice(0, 3).map((i) => {
            const paused = i.status === "paused";
            const going = paused || ["running", "queued"].includes(i.status);
            return (
              <Row
                key={i.id}
                title={i.status[0].toUpperCase() + i.status.slice(1)}
                detail={
                  i.relations +
                  (i.relations === 1 ? " connection" : " connections")
                }
                end={
                  going && (
                    <button
                      className="row-end"
                      aria-label={paused ? "Resume" : "Pause"}
                      disabled={p.busy}
                      onClick={() =>
                        void p.run(async () => {
                          await call("pause_improvement", {
                            id: i.id,
                            paused: !paused,
                          });
                          await reviews.reload();
                        })
                      }
                    >
                      {paused ? <Play size={20} /> : <Pause size={20} />}
                    </button>
                  )
                }
              />
            );
          })}
        </Group>
      )}
      <Group>
        <Confirm
          label="Delete memory"
          icon={<Trash2 size={20} />}
          danger
          busy={p.busy}
          confirm={() =>
            void p.run(async () => {
              await call("delete_memory", { id: m.id });
              await changed();
              p.back();
            })
          }
        />
      </Group>
    </Page>
  );
}

function Versions({ id }: { id: string }) {
  const versions = useRead(async () =>
    (await call<Version[]>("memory_history")).filter((v) => v.memory_id === id),
  );
  return (
    <Loaded from={versions}>
      {(rows) =>
        rows.length ? (
          rows.map((v, i) => (
            <Row key={i} title={v.content} detail={v.reason ?? ""} />
          ))
        ) : (
          <Row title="No earlier versions" />
        )
      }
    </Loaded>
  );
}
