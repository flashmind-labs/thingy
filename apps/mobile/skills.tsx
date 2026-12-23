import { useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { BookOpen, Trash2, Undo2 } from "lucide-react";
import { call, Loaded, useRead, type Screen } from "./read";
import { Confirm, Empty, Field, Group, Page, Row, Switch } from "./ui";

type Skill = {
  id: string;
  name: string;
  description: string;
  body: string;
  enabled: boolean;
};

export function Skills(p: Screen) {
  const [open, show] = useState<string | null>(null);
  const list = useRead(() => invoke<Skill[]>("skills"));
  const skill = list.data?.find((s) => s.id === open) ?? null;
  function change(action: () => Promise<unknown>, done = () => {}) {
    void p.run(async () => {
      await action();
      await list.reload();
      done();
    });
  }
  if (skill)
    return (
      <Editor
        {...p}
        key={skill.id}
        skill={skill}
        back={() => show(null)}
        change={change}
      />
    );
  return (
    <Page title="Skills" back={p.back} busy={p.busy}>
      <Loaded from={list}>
        {(skills) =>
          skills.length ? (
            <Group>
              {skills.map((s) => (
                <Row
                  key={s.id}
                  title={s.name}
                  detail={s.description}
                  busy={p.busy}
                  open={() => show(s.id)}
                  end={
                    <Switch
                      label={s.name + " on"}
                      on={s.enabled}
                      busy={p.busy}
                      change={() =>
                        change(() =>
                          call("update_skill", {
                            id: s.id,
                            enabled: !s.enabled,
                          }),
                        )
                      }
                    />
                  }
                />
              ))}
            </Group>
          ) : (
            <Empty title="No skills yet" icon={<BookOpen size={40} />}>
              <p>
                Ask Thingy in a chat to remember how you like something done.
              </p>
            </Empty>
          )
        }
      </Loaded>
    </Page>
  );
}

function Editor({
  skill: s,
  change,
  ...p
}: Screen & {
  skill: Skill;
  change: (action: () => Promise<unknown>, done?: () => void) => void;
}) {
  function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    change(
      () =>
        call("update_skill", {
          id: s.id,
          name: data.get("name"),
          description: data.get("description"),
          body: data.get("body"),
        }),
      p.back,
    );
  }
  return (
    <Page
      title="Edit skill"
      back={p.back}
      busy={p.busy}
      footer={
        <button className="dbtn pri" form="skill" disabled={p.busy}>
          Save skill
        </button>
      }
    >
      <form id="skill" onSubmit={save}>
        <Field label="Name">
          <input name="name" required defaultValue={s.name} />
        </Field>
        <Field label="Description">
          <input name="description" defaultValue={s.description} />
        </Field>
        <Field label="Instructions">
          <textarea name="body" required rows={12} defaultValue={s.body} />
        </Field>
      </form>
      <Group>
        <Confirm
          label="Undo changes"
          text="The skill goes back to how it was before its last change."
          icon={<Undo2 size={20} />}
          busy={p.busy}
          confirm={() => change(() => call("undo_skill", { id: s.id }), p.back)}
        />
        <Confirm
          label="Delete skill"
          text="The skill is deleted for good."
          icon={<Trash2 size={20} />}
          danger
          busy={p.busy}
          confirm={() =>
            change(() => call("delete_skill", { id: s.id }), p.back)
          }
        />
      </Group>
    </Page>
  );
}
