import {
  useEffectEvent,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  Menu,
  UserRound,
  LayoutDashboard,
  SlidersHorizontal,
  ChevronRight,
  Plus,
  Search,
  ScanLine,
  RefreshCw,
  Pin,
  Trash2,
  Settings2,
  Archive,
  Mail,
  MailOpen,
  X,
  SquarePen,
  Pencil,
  Check,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { AvatarFace } from "../desktop/src/ui/avatar.tsx";
import {
  normalizeBotColor,
  type Bot,
} from "../desktop/src/lists/bots-state.ts";

export type Chat = {
  id: string;
  title: string;
  pinned: boolean;
  updated_at: number;
  bot_id: string | null;
  /** Closed: left out of the list, found by searching. */
  archived: boolean;
  unread: boolean;
};

export function Drawer({
  visible,
  newChat,
  setVisible,
  close,
  children,
}: {
  visible: boolean;
  newChat: (() => void) | null;
  setVisible: (next: boolean) => void;
  close: () => void;
  children: ReactNode;
}) {
  const canStart = useEffectEvent(() => newChat !== null);
  const startFresh = useEffectEvent(() => newChat?.());
  const dialog = useRef<HTMLDialogElement>(null);
  const [wide, setWide] = useState(
    () => matchMedia("(min-width: 700px)").matches,
  );
  useEffect(() => {
    const media = matchMedia("(min-width: 700px)");
    const update = () => {
      setWide(media.matches);
      close();
    };
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, [close]);
  useEffect(() => {
    const node = dialog.current;
    if (visible) node?.showModal();
    else node?.close();
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    let drag: {
      x: number;
      y: number;
      distance: number;
      action: "pending" | "open" | "close" | "new";
      conversation: HTMLElement | null;
    } | null = null;

    function start(event: TouchEvent) {
      if (drag) {
        cancel();
        return;
      }
      const touch = event.touches[0];
      const target = event.target;
      if (
        !touch ||
        event.touches.length !== 1 ||
        !(target instanceof Element) ||
        target.closest(
          "input,textarea,select,pre,table,.katex,a,.bot-strip,dialog.chat-menu,.nt,.dmodel-pick",
        ) ||
        document.querySelector(".chat-menu[open]")
      )
        return;
      const conversation = target.closest<HTMLElement>(".conversation");
      if (!visible && !conversation) return;
      drag = {
        x: touch.clientX,
        y: touch.clientY,
        distance: 0,
        action: "pending",
        conversation,
      };
    }

    function move(event: TouchEvent) {
      const t = event.touches[0];
      if (!drag || !t) return;
      const dx = t.clientX - drag.x;
      if (drag.action === "pending") {
        const dy = Math.abs(t.clientY - drag.y);
        if (Math.max(dy, Math.abs(dx)) < 10) return;
        if (
          Math.abs(dx) < dy * 1.6 ||
          window.getSelection()?.isCollapsed === false
        ) {
          drag = null;
          return;
        }
        if (visible && dx < 0) drag.action = "close";
        else if (!visible && dx > 0 && node) drag.action = "open";
        else if (!visible && dx < 0 && canStart()) drag.action = "new";
        else {
          drag = null;
          return;
        }
        if (node && drag.action !== "new") {
          node.classList.add("dragging");
          if (!node.open) node.showModal();
        }
      }
      drag.distance = Math.max(0, drag.action === "open" ? dx : -dx);
      if (reduced.matches) return;
      if (drag.action === "new") {
        drag.conversation?.style.setProperty(
          "--swipe",
          -Math.min(96, drag.distance * 0.46) + "px",
        );
      } else if (node) {
        const fraction = Math.min(1, drag.distance / node.offsetWidth);
        node.style.setProperty(
          "--slide",
          String(visible ? 1 - fraction : fraction),
        );
      }
    }

    function finish(event: TouchEvent) {
      if (!drag) return;
      const { action, distance, conversation } = drag;
      drag = null;
      const commit =
        event.type === "touchend" &&
        distance >= Math.min(88, innerWidth * 0.22);
      if (action === "new") {
        conversation?.style.removeProperty("--swipe");
        if (commit) startFresh();
      } else if (action !== "pending" && node) {
        const next = commit ? !visible : visible;
        node.classList.remove("dragging");
        node.style.removeProperty("--slide");
        if (!next) node.close();
        setVisible(next);
      }
    }
    function cancel() {
      drag?.conversation?.style.removeProperty("--swipe");
      node?.classList.remove("dragging");
      node?.style.removeProperty("--slide");
      if (!visible) node?.close();
      drag = null;
    }
    document.addEventListener("touchstart", start, { passive: true });
    document.addEventListener("touchmove", move, { passive: true });
    document.addEventListener("touchend", finish);
    document.addEventListener("touchcancel", finish);
    return () => {
      if (drag) cancel();
      document.removeEventListener("touchstart", start);
      document.removeEventListener("touchmove", move);
      document.removeEventListener("touchend", finish);
      document.removeEventListener("touchcancel", finish);
    };
  }, [visible, wide, setVisible]);
  if (wide) return <aside id="pane-box">{children}</aside>;
  return (
    <dialog
      id="pane-box"
      aria-label="Chats"
      ref={dialog}
      onCancel={close}
      onClick={(e) => {
        if (
          e.target === e.currentTarget &&
          e.clientX > e.currentTarget.getBoundingClientRect().right
        )
          close();
      }}
    >
      {children}
    </dialog>
  );
}

export function Header({
  children,
  title,
  bot,
  find,
  show,
  start,
  busy,
}: {
  children: ReactNode;
  title: string;
  bot: Bot | null;
  /** Opens or closes the search in this chat, `null` when it has no messages. */
  find: (() => void) | null;
  show: () => void;
  start: () => void;
  busy: boolean;
}) {
  return (
    <header className="cc-brand">
      <button className="drawer-toggle" aria-label="Chats" onClick={show}>
        <Menu size={23} />
      </button>
      {bot && (
        <AvatarFace
          mood="idle"
          color={normalizeBotColor(bot.avatar_color)}
          still
        />
      )}
      <b>{title}</b>
      {find && (
        <button aria-label="Find messages" onClick={find}>
          <Search size={20} />
        </button>
      )}
      <button aria-label="New chat" disabled={busy} onClick={start}>
        <SquarePen size={21} />
      </button>
      {children}
    </header>
  );
}

type Actions = {
  workspace: (page: import("./workspace").Page) => void;
  listState: "loading" | "ready" | "offline";
  opening: boolean;
  chats: Chat[];
  current: Chat;
  bots: Bot[];
  busy: boolean;
  activity: (id: string) => string;
  open: (chat: Chat) => void;
  start: (bot: Bot | null) => void;
  close: () => void;
  settings: (page: "bots" | "create") => void;
  link: () => void;
  refresh: () => void;
  deleted: (id: string) => Promise<void>;
  changed: (chat: Chat) => void;
};
type SearchMatch = { session: Chat; snippet: string };
type SearchResult = { term: string; matches: SearchMatch[] | null };

const recentLimit = 10;
const workspacePages = [
  { page: "Profile", Icon: UserRound },
  { page: "Dashboards", Icon: LayoutDashboard },
  { page: "Preferences", Icon: SlidersHorizontal },
] as const;

const time = new Intl.DateTimeFormat(undefined, {
  hour: "numeric",
  minute: "2-digit",
});
const weekday = new Intl.DateTimeFormat(undefined, { weekday: "short" });
const day = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
});
/// When a chat last changed: the time today, the weekday this week, or the date.
function lastChange(at: number) {
  const midnight = new Date().setHours(0, 0, 0, 0);
  if (at >= midnight) return time.format(at);

  return (at > midnight - 6 * 86_400_000 ? weekday : day).format(at);
}

export function Sidebar(p: Actions) {
  const [expanded, expand] = useState(false);
  const scroll = useRef<HTMLDivElement>(null);
  const [query, search] = useState("");
  const [selected, select] = useState<Chat | null>(null);
  const bots = p.bots.filter((b) => b.enabled);
  const term = query.trim().toLowerCase();
  const [results, setResults] = useState<SearchResult | null>(null);
  useEffect(() => {
    if (!term) return;
    let active = true;
    const timer = setTimeout(async () => {
      const matches = await invoke<SearchMatch[]>("search_sessions", {
        request: { query: term },
      }).catch(() => null);
      if (active) setResults({ term, matches });
    }, 200);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [term, p.chats.length]);

  const searching = term && results?.term !== term;
  const matches = results?.term === term ? results.matches : null;
  const snippets = new Map(matches?.map((m) => [m.session.id, m.snippet]));
  const filtered = [
    // The list's own copy is newer once a chat found here is changed.
    ...(matches ?? []).map(
      (m) => p.chats.find((c) => c.id === m.session.id) ?? m.session,
    ),
    ...p.chats.filter(
      (c) => !snippets.has(c.id) && c.title.toLowerCase().includes(term),
    ),
  ].filter((c) => term || !c.archived);
  const pinned = filtered.filter((c) => c.pinned);
  const history = filtered
    .filter((c) => !c.pinned)
    .sort((a, b) => b.updated_at - a.updated_at);
  const groups = [
    { label: "Pinned", rows: pinned },
    {
      label: term ? "Results" : expanded ? "History" : "Recent",
      rows: term
        ? history
        : expanded
          ? history.filter((c) => !bots.some((b) => b.id === c.bot_id))
          : history.slice(0, recentLimit),
    },
    ...(!term && expanded
      ? bots.map((bot) => ({
          label: bot.name,
          rows: history.filter((c) => c.bot_id === bot.id),
        }))
      : []),
  ];
  return (
    <div className="side-content">
      <div className="list-head">
        <h1>Chats</h1>
        <button aria-label="Refresh" disabled={p.busy} onClick={p.refresh}>
          <RefreshCw size={17} />
        </button>
        <button
          className="drawer-toggle"
          aria-label="Close chats"
          onClick={p.close}
        >
          <X size={20} />
        </button>
      </div>
      <button
        className="dbtn pri start"
        disabled={p.busy}
        onClick={() => p.start(null)}
      >
        <Plus size={18} />
        New chat
      </button>
      <div className="bot-strip" role="group" aria-label="Bots">
        {bots.map((b) => (
          <button
            type="button"
            className="bot-chip"
            key={b.id}
            disabled={p.busy}
            aria-current={p.current.bot_id === b.id}
            onClick={() => p.start(b)}
          >
            <AvatarFace
              mood="idle"
              color={normalizeBotColor(b.avatar_color)}
              still
            />
            <span>{b.name}</span>
          </button>
        ))}
        <button
          className="bot-add"
          disabled={p.busy}
          onClick={() => p.settings("create")}
        >
          <Plus size={16} />
          New bot
        </button>
      </div>
      <label className="filter">
        <Search size={17} />
        <input
          type="search"
          placeholder="Search chats"
          value={query}
          onChange={(e) => {
            if (e.target.value.trim().toLowerCase() !== term) setResults(null);
            search(e.target.value);
            scroll.current?.scrollTo(0, 0);
          }}
        />
      </label>
      {p.opening || p.listState === "loading" ? (
        <div className="work-status" role="status">
          {p.opening ? "Loading chat…" : "Loading chats…"}
        </div>
      ) : p.listState === "offline" ? (
        <button className="dbtn" disabled={p.busy} onClick={p.refresh}>
          Couldn’t load chats. Retry
        </button>
      ) : null}
      {searching ? (
        <small role="status">Searching messages…</small>
      ) : (
        term &&
        !matches && <small role="status">Showing title matches only</small>
      )}
      <div className="side-scroll" ref={scroll}>
        <div id="list">
          {groups.map(({ label, rows }, index) => {
            return (
              (rows.length > 0 || (label === "History" && expanded)) && (
                <div key={index}>
                  <div className="history-heading">
                    <h3>{label}</h3>
                    {index === 1 &&
                      !term &&
                      (history.length > recentLimit ||
                        history.some((c) =>
                          bots.some((b) => b.id === c.bot_id),
                        )) && (
                        <button
                          aria-expanded={expanded}
                          onClick={() => {
                            expand(!expanded);
                            scroll.current?.scrollTo(0, 0);
                          }}
                        >
                          {expanded
                            ? "Show less"
                            : "Show all (" + history.length + ")"}
                          <ChevronRight size={14} />
                        </button>
                      )}
                  </div>
                  {rows.map((chat) => (
                    <ChatRow
                      key={chat.id}
                      chat={chat}
                      snippet={snippets.get(chat.id) ?? ""}
                      activity={p.activity(chat.id)}
                      bot={p.bots.find((b) => b.id === chat.bot_id) ?? null}
                      busy={p.busy}
                      current={p.current.id === chat.id}
                      open={p.open}
                      menu={() => select(chat)}
                    />
                  ))}
                </div>
              )
            );
          })}
        </div>
        {selected && (
          <ChatMenu
            chat={selected}
            busy={p.busy}
            close={() => select(null)}
            changed={p.changed}
            deleted={p.deleted}
          />
        )}
        {p.listState === "ready" && !searching && !filtered.length && (
          <p className="empty">
            {query ? "No matching chats" : "No chats yet"}
          </p>
        )}
      </div>
      <footer>
        <div className="workspace-links">
          {workspacePages.map(({ page, Icon }) => (
            <button
              key={page}
              disabled={p.busy}
              onClick={() => p.workspace(page)}
            >
              <Icon size={20} />
              {page}
            </button>
          ))}
        </div>
        <div className="side-actions">
          <button disabled={p.busy} onClick={() => p.settings("bots")}>
            <Settings2 size={18} />
            Bots & settings
          </button>
          <button disabled={p.busy} onClick={p.link}>
            <ScanLine size={18} />
            Link a device
          </button>
        </div>
      </footer>
    </div>
  );
}

function ChatMenu({
  chat,
  busy,
  close,
  changed,
  deleted,
}: {
  chat: Chat;
  busy: boolean;
  close: () => void;
  changed: Actions["changed"];
  deleted: Actions["deleted"];
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [mode, setMode] = useState<"actions" | "rename" | "delete">("actions");
  const [title, edit] = useState(chat.title);
  const [saving, save] = useState(false);
  const [error, fail] = useState("");
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  async function apply(
    action: "rename" | "pin" | "unread" | "archive" | "delete",
  ) {
    if (saving || busy) return;
    save(true);
    try {
      if (action === "delete") {
        await invoke("delete_chat", { request: { id: chat.id } });
        await deleted(chat.id);
      } else if (action === "unread") {
        const unread = !chat.unread;
        const command = unread ? "unread_chat" : "read_chat";
        await invoke(command, { request: { id: chat.id } });
        changed({ ...chat, unread });
      } else {
        const [command, patch] =
          action === "pin"
            ? ["pin_chat", { pinned: !chat.pinned }]
            : action === "archive"
              ? ["archive_chat", { archived: !chat.archived }]
              : ["rename_chat", { title: title.trim() }];
        await invoke(command, { request: { id: chat.id, ...patch } });
        changed({ ...chat, ...patch });
      }
      close();
    } catch (e) {
      fail(String(e));
      save(false);
    }
  }
  return (
    <dialog
      className="chat-menu"
      aria-label="Chat actions"
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        if (!saving) close();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget && !saving) close();
      }}
    >
      <div>
        <h3>{chat.title || "Untitled"}</h3>
        {mode === "actions" && (
          <>
            <button disabled={saving} onClick={() => setMode("rename")}>
              <Pencil size={18} />
              Rename
            </button>
            <button disabled={saving} onClick={() => void apply("pin")}>
              <Pin size={18} />
              {chat.pinned ? "Unpin" : "Pin"}
            </button>
            <button disabled={saving} onClick={() => void apply("unread")}>
              {chat.unread ? <MailOpen size={18} /> : <Mail size={18} />}
              {chat.unread ? "Mark as read" : "Mark as unread"}
            </button>
            <button disabled={saving} onClick={() => void apply("archive")}>
              <Archive size={18} />
              {chat.archived ? "Restore" : "Archive"}
            </button>
            <button
              className="danger"
              disabled={saving}
              onClick={() => setMode("delete")}
            >
              <Trash2 size={18} />
              Delete
            </button>
          </>
        )}
        {mode === "rename" && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (title.trim()) void apply("rename");
            }}
          >
            <input
              aria-label="Chat title"
              autoFocus
              value={title}
              onChange={(e) => edit(e.target.value)}
            />
            <button disabled={saving || !title.trim()}>
              <Check size={18} />
              Save name
            </button>
          </form>
        )}
        {mode === "delete" && (
          <>
            <p>Delete this chat and all its messages? This cannot be undone.</p>
            <button
              className="danger"
              disabled={saving}
              onClick={() => void apply("delete")}
            >
              Delete permanently
            </button>
          </>
        )}
        {error && (
          <p role="alert" className="derr">
            {error}
          </p>
        )}
        <button disabled={saving} onClick={close}>
          Cancel
        </button>
      </div>
    </dialog>
  );
}

function ChatRow({
  snippet,
  activity,
  chat,
  bot,
  current,
  busy,
  open,
  menu,
}: {
  chat: Chat;
  bot: Bot | null;
  current: boolean;
  snippet: string;
  activity: string;
  busy: boolean;
  open: Actions["open"];
  menu: () => void;
}) {
  const press = useRef<{ timer: number; x: number; y: number } | null>(null);
  const held = useRef(false);
  function cancel() {
    if (press.current) window.clearTimeout(press.current.timer);
    press.current = null;
  }
  useEffect(() => cancel, []);
  function hold() {
    cancel();
    held.current = true;
    menu();
  }
  return (
    <div className="chat-row">
      <button
        className={chat.unread ? "dchat unread" : "dchat"}
        aria-label={
          chat.unread ? `${chat.title || "Untitled"}, unread` : undefined
        }
        aria-current={current}
        disabled={busy}
        aria-haspopup="dialog"
        onPointerDown={(e) => {
          held.current = false;
          cancel();
          if (e.button !== 0 || !e.isPrimary) return;
          press.current = {
            timer: window.setTimeout(hold, 450),
            x: e.clientX,
            y: e.clientY,
          };
        }}
        onPointerMove={(e) => {
          const p = press.current;
          if (p && Math.hypot(e.clientX - p.x, e.clientY - p.y) > 9) cancel();
        }}
        onPointerUp={cancel}
        onPointerCancel={cancel}
        onPointerLeave={cancel}
        onContextMenu={(e) => {
          e.preventDefault();
          hold();
        }}
        onClick={(e) => {
          if (!held.current || e.detail === 0) open(chat);
          held.current = false;
        }}
      >
        <span className="t">
          <span>{chat.title || "Untitled"}</span>
          {snippet && <small className="search-snippet">{snippet}</small>}
          {bot && <small>{bot.name}</small>}
          {chat.archived && <small>Archived</small>}
          {activity && <small className="run-state">{activity}</small>}
        </span>
        {chat.updated_at > 0 && (
          <time dateTime={new Date(chat.updated_at).toISOString()}>
            {lastChange(chat.updated_at)}
          </time>
        )}
      </button>
    </div>
  );
}
