import { useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CalendarClock, MessageCircle, Play, Plus, Trash2 } from "lucide-react";
import {
  CRON_DAYS,
  DAY_NAMES,
  routineFields,
  routineWhen,
  scheduleOf,
  type Repeat,
  type ScheduleFields,
} from "../desktop/src/lists/schedule-state.ts";
import { call, Loaded, useRead, type ListScreen } from "./read";
import { Confirm, Empty, Field, Group, Page, Pick, Row, Switch } from "./ui";

export type Routine = {
  chat_id: string | null;
  id: string;
  label: string;
  prompt: string;
  enabled: boolean;
  schedule: string;
  bot_id: string | null;
};
type View =
  { kind: "list" } | { kind: "new" } | { kind: "routine"; id: string };

export function Routines(p: ListScreen & { routine: string | null }) {
  const [view, show] = useState<View>(
    p.routine ? { kind: "routine", id: p.routine } : { kind: "list" },
  );
  const list = useRead(() => invoke<Routine[]>("routines"));
  const open =
    view.kind === "routine"
      ? (list.data?.find((r) => r.id === view.id) ?? null)
      : null;
  function change(action: () => Promise<unknown>, done = () => {}) {
    void p.run(async () => {
      await action();
      await list.reload();
      done();
    });
  }
  const toList = () => show({ kind: "list" });
  if (view.kind === "new" || open)
    return (
      <Editor
        key={open?.id ?? "new"}
        {...p}
        routine={open}
        back={p.routine && open ? p.back : toList}
        done={toList}
        change={change}
      />
    );
  const add = () => show({ kind: "new" });
  return (
    <Page
      title="Routines"
      back={p.back}
      busy={p.busy}
      action={
        <button aria-label="New routine" onClick={add}>
          <Plus size={24} />
        </button>
      }
    >
      <Loaded from={list}>
        {(routines) =>
          routines.length ? (
            <Group>
              {routines.map((r) => (
                <Row
                  key={r.id}
                  title={r.label || "Reminder"}
                  detail={[
                    routineWhen(r.schedule),
                    p.bots.find((b) => b.id === r.bot_id)?.name,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                  busy={p.busy}
                  open={() => show({ kind: "routine", id: r.id })}
                  end={
                    <Switch
                      label={(r.label || "Reminder") + " on"}
                      on={r.enabled}
                      busy={p.busy}
                      change={() =>
                        change(() =>
                          call("update_routine", {
                            id: r.id,
                            enabled: !r.enabled,
                            clear_bot: false,
                          }),
                        )
                      }
                    />
                  }
                />
              ))}
            </Group>
          ) : (
            <Empty title="No routines yet" icon={<CalendarClock size={40} />}>
              <p>Give Thingy something to do every day, or at a set time.</p>
              <button className="dbtn pri" onClick={add}>
                <Plus size={19} />
                New routine
              </button>
            </Empty>
          )
        }
      </Loaded>
    </Page>
  );
}

const repeats: readonly (readonly [Repeat, string])[] = [
  ["day", "Every day"],
  ["weekdays", "Weekdays"],
  ["week", "Weekly"],
  ["hour", "Every hour"],
  ["once", "Once"],
  ["cron", "Cron"],
];

function Editor(
  p: ListScreen & {
    routine: Routine | null;
    done: () => void;
    change: (action: () => Promise<unknown>, done?: () => void) => void;
  },
) {
  const r = p.routine;
  const [when, set] = useState<ScheduleFields>(() => ({
    repeat: "day",
    days: [1],
    time: "08:00",
    date: "",
    cron: "",
    ...(r && routineFields(r.schedule)),
  }));
  const [bot, run] = useState(r?.bot_id ?? "");
  const [error, fail] = useState("");
  function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    const schedule =
      when.repeat === "place" && r ? r.schedule : scheduleOf(when);
    if (!schedule) {
      fail("Say when it runs.");
      return;
    }
    fail("");
    const fields = { label: data.get("label"), schedule, bot_id: bot || null };
    p.change(
      () =>
        r
          ? call("update_routine", { id: r.id, ...fields, clear_bot: !bot })
          : call("create_routine", { ...fields, prompt: data.get("prompt") }),
      p.done,
    );
  }
  function openChat(id: Promise<string>) {
    return id.then((chat) =>
      p.openChat(chat, r?.label ?? "", r?.bot_id ?? null),
    );
  }
  return (
    <Page
      title={r ? "Edit routine" : "New routine"}
      back={p.back}
      busy={p.busy}
      footer={
        <>
          {error && (
            <p role="alert" className="derr">
              {error}
            </p>
          )}
          <button className="dbtn pri" form="routine" disabled={p.busy}>
            {r ? "Save routine" : "Create routine"}
          </button>
        </>
      }
    >
      <form id="routine" onSubmit={save}>
        <Field label="Name">
          <input
            name="label"
            placeholder="Morning briefing"
            required
            defaultValue={r?.label ?? ""}
          />
        </Field>
        {!r && (
          <Field label="What should Thingy do?">
            <textarea
              name="prompt"
              placeholder="Summarise my calendar and the weather"
              required
            />
          </Field>
        )}
        <Group label="When">
          {when.repeat === "place" && r ? (
            <Row
              title={routineWhen(r.schedule)}
              detail="Change what starts it in a chat."
            />
          ) : (
            <Pick
              label="Repeat"
              value={when.repeat}
              options={repeats}
              change={(value) => {
                const repeat = repeats.find(([id]) => id === value)?.[0];
                if (repeat) set({ ...when, repeat });
              }}
            />
          )}
          {when.repeat === "week" && (
            <div className="days" role="group" aria-label="Days">
              {CRON_DAYS.map((d) => (
                <button
                  type="button"
                  key={d}
                  aria-label={DAY_NAMES[d]}
                  aria-pressed={when.days.includes(d)}
                  onClick={() =>
                    set({
                      ...when,
                      days: when.days.includes(d)
                        ? when.days.filter((x) => x !== d)
                        : [...when.days, d],
                    })
                  }
                >
                  {DAY_NAMES[d][0]}
                </button>
              ))}
            </div>
          )}
          {when.repeat === "once" && (
            <label className="row entry">
              <span>Date</span>
              <input
                type="date"
                required
                value={when.date}
                onChange={(e) => set({ ...when, date: e.target.value })}
              />
            </label>
          )}
          {when.repeat === "cron" ? (
            <label className="row entry">
              <span>Cron</span>
              <input
                className="mono"
                placeholder="30 7 * * 1-5"
                required
                value={when.cron}
                onChange={(e) => set({ ...when, cron: e.target.value })}
              />
            </label>
          ) : (
            when.repeat !== "place" && (
              <label className="row entry">
                <span>{when.repeat === "hour" ? "Minute past" : "Time"}</span>
                <input
                  type="time"
                  required
                  value={when.time}
                  onChange={(e) => set({ ...when, time: e.target.value })}
                />
              </label>
            )
          )}
          <Pick
            label="Run as"
            value={bot}
            options={[
              ["", "Thingy"],
              ...p.bots
                .filter((b) => b.enabled || b.id === bot)
                .map((b) => [b.id, b.name] as const),
            ]}
            change={run}
          />
        </Group>
      </form>
      {r && (
        <>
          <Group
            label="What it does"
            note="To change this, ask Thingy in the routine’s chat."
          >
            <p className="prose">{r.prompt}</p>
          </Group>
          <Group>
            <Confirm
              label="Run now"
              icon={<Play size={20} />}
              busy={p.busy}
              confirm={() =>
                void p.run(() =>
                  openChat(call<string>("run_routine", { id: r.id })),
                )
              }
            />
            <Row
              title="Open chat"
              icon={<MessageCircle size={20} />}
              busy={p.busy}
              open={() =>
                void p.run(() =>
                  openChat(call<string>("open_routine", { id: r.id })),
                )
              }
            />
          </Group>
          <Group>
            <Confirm
              label="Delete routine"
              text="The routine stops running."
              icon={<Trash2 size={20} />}
              danger
              busy={p.busy}
              confirm={() =>
                p.change(() => call("delete_routine", { id: r.id }), p.done)
              }
            />
          </Group>
        </>
      )}
    </Page>
  );
}
