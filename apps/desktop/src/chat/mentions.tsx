// The `@` menu of the chat's prompt: people, apps, chats, routines and skills to point Thingy at.
// Keys stay in the prompt, so typing goes on while the menu is open.

import { Fragment, useEffect, useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { z } from "zod/v4";
import { S } from "../bar/core.ts";
import { routineWhen } from "../lists/schedule-state.ts";
import { pushLayer } from "../ui/escape.ts";
import { formatAgo } from "../ui/format.ts";
import { Icon, type IconName } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { insert } from "./compose.ts";
import { found, matchAt, MENTION_KINDS, Picks, typedMention, type Mention, type MentionItem, type MentionKind, type Typed } from "./mentions-state.ts";

const picks = new Picks();

/// What the picks in `text` point at, as the server takes them.
export const mentionsIn = (text: string): Mention[] => picks.in(text);

const KINDS: Record<MentionKind, { label: string; icon: IconName }> = {
  person: { label: "People", icon: "user" },
  app: { label: "Apps", icon: "app" },
  chat: { label: "Chats", icon: "chat" },
  routine: { label: "Routines", icon: "routine" },
  skill: { label: "Skills", icon: "skill" },
};

const PEOPLE = z.object({ people: z.array(z.object({ id: z.string(), name: z.string(), relation: z.string() })) });
const APPS = z.array(z.object({ slug: z.string(), name: z.string(), connected: z.boolean() }));
const SERVERS = z.array(z.object({ id: z.string(), name: z.string(), connected: z.boolean() }));
const CHATS = z.array(z.object({ id: z.string(), title: z.string(), updated_at: z.number(), archived: z.boolean().optional() }));
const ROUTINES = z.array(z.object({ id: z.string(), label: z.string(), schedule: z.string() }));
const SKILLS = z.array(z.object({ id: z.string(), name: z.string(), description: z.string(), enabled: z.boolean() }));

/// Each list the menu reads and what it lists of it.
const SOURCES: Record<string, (value: unknown) => MentionItem[]> = {
  get_user_profile: value => PEOPLE.parse(value).people.map(({ id, name, relation }) => ({ kind: "person", id, name, note: relation })),
  list_apps: value => APPS.parse(value).filter(app => app.connected).map(({ slug, name }) => ({ kind: "app", id: slug, name, note: "" })),
  list_mcp_servers: value => SERVERS.parse(value).filter(server => server.connected).map(({ id, name }) => ({ kind: "app", id, name, note: "MCP server" })),
  list_sessions: value => CHATS.parse(value).filter(chat => !chat.archived).sort((a, b) => b.updated_at - a.updated_at)
    .map(({ id, title, updated_at }) => ({ kind: "chat", id, name: title, note: formatAgo(updated_at, "chat") })),
  list_crons: value => ROUTINES.parse(value).map(({ id, label, schedule }) => ({ kind: "routine", id, name: label, note: routineWhen(schedule) })),
  list_skills: value => SKILLS.parse(value).filter(skill => skill.enabled).map(({ id, name, description }) => ({ kind: "skill", id, name, note: description })),
};

/// What each source last answered, shown while it is read again.
const lists = new Map<string, MentionItem[]>();

/// Reads every list again, calling `changed` as each answers, so a slow one holds up none of the rest.
function readLists(changed: () => void) {
  if (!S.server) return;

  for (const [command, items] of Object.entries(SOURCES)) {
    invoke<unknown>(command).then(value => {
      // A server without the list answers null.
      const read = value === null ? [] : items(value);
      lists.set(command, read.map(item => ({ ...item, name: item.name.replace(/\s+/g, " ").trim() })).filter(item => item.name));
      changed();
    }).catch((error: unknown) => console.warn(`reading ${command} for the @ menu:`, error));
  }
}

const allItems = () => Object.keys(SOURCES).flatMap(command => lists.get(command) ?? []).filter(item => item.kind !== "chat" || item.id !== S.session);

/// The name with what was typed marked.
function Marked({ name, query }: { name: string; query: string }) {
  const at = query ? matchAt(name, query) : -1;
  return <span className="nm">{at < 0 ? name : <>{name.slice(0, at)}<b>{name.slice(at, at + query.length)}</b>{name.slice(at + query.length)}</>}</span>;
}

/// The room the menu keeps to the window's edges, and the most height it takes.
const EDGE = 12, TALLEST = 344;

export function MentionMenu({ field }: { field: RefObject<HTMLTextAreaElement | null> }) {
  const [typed, setTyped] = useState<Typed | null>(null);
  const [lit, setLit] = useState(0);
  const [, setLists] = useState(0);
  /// The `@` whose menu was closed or picked from: it stays closed until it is gone.
  const closedAt = useRef<number | null>(null);
  const menu = useRef<HTMLDivElement>(null);
  const listId = useId();
  // Sending or opening another chat changes the text without an input event.
  const there = typed !== null && field.current?.value[typed.at] === "@";
  const rows = there ? found(allItems(), typed.query) : [];
  const open = rows.length > 0;
  const current = Math.min(lit, rows.length - 1);

  const close = () => {
    closedAt.current = typed?.at ?? null;
    setTyped(null);
  };

  const pick = (item: MentionItem) => {
    const ask = field.current;
    if (!ask || !typed) return;
    const end = ask.selectionEnd, space = ask.value[end] === " " ? "" : " ";
    closedAt.current = typed.at;
    ask.setSelectionRange(typed.at, end);
    insert(ask, `@${picks.add(item)}${space}`);
    setTyped(null);
  };

  // The prompt outlives its draws, so its listeners go through the newest ones.
  const reading = useRef(false);
  const read = () => {
    const ask = field.current;
    const next = ask && document.activeElement === ask && ask.selectionStart === ask.selectionEnd ? typedMention(ask.value, ask.selectionStart) : null;

    if (!next) {
      closedAt.current = null;
      reading.current = false;
      setTyped(null);
      return;
    }

    // A bare `@` was typed just now, such as in the place of one already sent.
    if (next.at === closedAt.current && next.query) return setTyped(null);
    closedAt.current = null;

    if (!reading.current) {
      reading.current = true;
      readLists(() => setLists(count => count + 1));
    }
    if (next.at !== typed?.at || next.query !== typed.query) setLit(0);
    setTyped(next);
  };

  const press = (event: KeyboardEvent) => {
    if (!open || event.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;

    switch (event.key) {
      case "ArrowDown": setLit((current + 1) % rows.length); break;
      case "ArrowUp": setLit((current + rows.length - 1) % rows.length); break;
      case "Enter":
      case "Tab": pick(rows[current]); break;
      default: return;
    }

    // Return would also send the prompt.
    event.preventDefault();
    event.stopPropagation();
  };

  const latest = useRef({ read, press, close });
  latest.current = { read, press, close };

  useEffect(() => {
    const ask = field.current;
    if (!ask) return;
    const read = () => latest.current.read();
    const press = (event: KeyboardEvent) => latest.current.press(event);
    ask.addEventListener("input", read);
    ask.addEventListener("click", read);
    ask.addEventListener("blur", read);
    ask.addEventListener("keydown", press);
    return () => {
      ask.removeEventListener("input", read);
      ask.removeEventListener("click", read);
      ask.removeEventListener("blur", read);
      ask.removeEventListener("keydown", press);
    };
  }, [field]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && event.target !== field.current && !menu.current?.contains(event.target)) latest.current.close();
    };
    document.addEventListener("pointerdown", outside);
    const pop = pushLayer(() => latest.current.close());
    return () => {
      document.removeEventListener("pointerdown", outside);
      pop();
    };
  }, [field, open]);

  // Over the prompt, or under it where there is more room, as in a new chat.
  useLayoutEffect(() => {
    const box = menu.current, prompt = box?.closest(".dinput")?.getBoundingClientRect();
    if (!box || !prompt) return;
    const above = prompt.top - EDGE, below = window.innerHeight - prompt.bottom - EDGE;
    const up = above >= TALLEST || above >= below;
    box.dataset.side = up ? "above" : "below";
    box.style.maxHeight = `${Math.min(TALLEST, (up ? above : below) - EDGE)}px`;
  }, [open]);

  useLayoutEffect(() => {
    menu.current?.querySelector(`[data-index="${current}"]`)?.scrollIntoView({ block: "nearest" });
  }, [current, open]);

  useEffect(() => {
    const ask = field.current;
    if (!ask || !open) return;
    ask.setAttribute("aria-controls", listId);
    ask.setAttribute("aria-activedescendant", `${listId}-${current}`);
    return () => {
      ask.removeAttribute("aria-controls");
      ask.removeAttribute("aria-activedescendant");
    };
  }, [field, open, current, listId]);

  if (!open || !typed) return null;
  // The prompt keeps focus, so a phone's keyboard stays open.
  return <div className="dmention" id={listId} ref={menu} role="listbox" aria-label="Mention" onMouseDown={event => event.preventDefault()}>
    {MENTION_KINDS.map(kind => {
      const first = rows.findIndex(row => row.kind === kind);
      if (first < 0) return null;
      const { label, icon } = KINDS[kind];
      return <Fragment key={kind}>
        <div className="hd" role="presentation">{label}</div>
        {rows.filter(row => row.kind === kind).map((row, offset) => {
          const index = first + offset;
          return <div className="it" role="option" key={row.id} id={`${listId}-${index}`} data-index={index} aria-selected={index === current} onMouseMove={() => { if (index !== current) setLit(index); }} onClick={() => pick(row)}>
            <Icon name={icon} size={15} /><Marked name={row.name} query={typed.query} /><small>{row.note}</small>
          </div>;
        })}
      </Fragment>;
    })}
  </div>;
}
