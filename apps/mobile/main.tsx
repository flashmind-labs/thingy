import { useState, useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import { Channel, invoke } from "@tauri-apps/api/core";
import { Welcome } from "../desktop/src/chat/welcome.tsx";
import { AvatarFace } from "../desktop/src/ui/avatar.tsx";
import {
  ArrowUp,
  ChevronLeft,
  ScanLine,
  Plus,
  RefreshCw,
  Pin,
  Search,
} from "lucide-react";
import Markdown from "react-markdown";
import { Setup, LinkDevice, invite, type Invitation } from "./pairing";
import "./style.css";

type Chat = { id: string; title: string; pinned: boolean; updated_at: number };
type Message = [mine: boolean, text: string];
type Page =
  | { kind: "setup" }
  | { kind: "invite"; invitation: Invitation }
  | { kind: "list"; items: Chat[] }
  | { kind: "chat"; chat: Chat };

function App() {
  const [page, show] = useState<Page>({ kind: "setup" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [messages, setMessages] = useState<Message[]>([]);
  const [draft, edit] = useState("");
  const bottom = useRef<HTMLDivElement>(null);
  const [query, search] = useState("");
  const follow = useRef(true);
  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await action();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function list() {
    const items = await invoke<Chat[] | null>("chats");
    show(items === null ? { kind: "setup" } : { kind: "list", items });
  }
  useEffect(() => {
    void run(list);
  }, []);
  useEffect(() => {
    if (follow.current) bottom.current?.scrollIntoView();
  }, [messages]);
  async function open(chat: Chat, fresh = false) {
    const history = fresh
      ? []
      : await invoke<Message[]>("history", { id: chat.id });
    follow.current = true;
    setMessages(history);
    edit("");
    show({ kind: "chat", chat });
  }
  async function send(id: string, input = draft) {
    follow.current = true;
    const message = input.trim();
    const delta = new Channel<string>();
    const turns: Message[] = [...messages, [true, message]];
    let reply = "";
    delta.onmessage = (text) => {
      reply += text;
      setMessages([...turns, [false, reply]]);
    };
    setMessages(turns);
    edit("");
    await invoke("send", { id, message, delta });
  }
  function link() {
    void run(async () => show({ kind: "invite", invitation: await invite() }));
  }
  if (page.kind === "setup")
    return <Setup busy={busy} error={error} run={run} connected={list} />;
  return (
    <main className="cwin">
      <header className="cc-brand">
        {page.kind === "list" ? (
          <>
            <div className="cc-mark">
              <AvatarFace mood="idle" />
              <b>Thingy</b>
            </div>
            <button
              aria-label="Refresh"
              disabled={busy}
              onClick={() => void run(list)}
            >
              <RefreshCw size={18} />
            </button>
            <button disabled={busy} onClick={link}>
              <ScanLine size={19} />
              Link a device
            </button>
          </>
        ) : (
          <>
            <button disabled={busy} onClick={() => void run(list)}>
              <ChevronLeft size={20} />
              Chats
            </button>
            <b>{page.kind === "chat" ? page.chat.title : "Thingy"}</b>
          </>
        )}
      </header>
      {error && (
        <aside role="alert" className="derr">
          {error}
        </aside>
      )}
      {page.kind === "invite" ? (
        <LinkDevice invitation={page.invitation} again={link} />
      ) : page.kind === "list" ? (
        <section id="pane-box">
          <div className="list-head">
            <h1>Chats</h1>
            <button
              className="dbtn pri"
              disabled={busy}
              onClick={() =>
                void run(async () =>
                  open(
                    {
                      id: await invoke<string>("new_id"),
                      title: "New chat",
                      pinned: false,
                      updated_at: Date.now(),
                    },
                    true,
                  ),
                )
              }
            >
              <Plus size={18} />
              New chat
            </button>
          </div>
          <label className="filter">
            <Search size={17} />
            <input
              type="search"
              placeholder="Search chats"
              value={query}
              onChange={(event) => search(event.target.value)}
            />
          </label>
          <div id="list">
            {page.items
              .filter((item) =>
                item.title.toLowerCase().includes(query.trim().toLowerCase()),
              )
              .map((chat, i) => (
                <button
                  className="dchat"
                  data-i={i}
                  key={chat.id}
                  disabled={busy}
                  onClick={() => void run(() => open(chat))}
                >
                  <span className="t">
                    <span>{chat.title || "Untitled"}</span>
                  </span>
                  {chat.pinned && <Pin size={14} aria-label="Pinned" />}
                  {chat.updated_at > 0 && (
                    <span className="w">
                      {new Date(chat.updated_at).toLocaleDateString(undefined, {
                        month: "short",
                        day: "numeric",
                      })}
                    </span>
                  )}
                </button>
              ))}
          </div>
          <p className="empty">
            {query
              ? "No matching chats"
              : "Start a new chat to ask Thingy a question."}
          </p>
        </section>
      ) : (
        <>
          <section
            className="thread"
            onScroll={(event) => {
              const el = event.currentTarget;
              follow.current =
                el.scrollHeight - el.scrollTop - el.clientHeight < 70;
            }}
          >
            {messages.length === 0 && !busy && (
              <Welcome
                send={(text) => void run(() => send(page.chat.id, text))}
              />
            )}
            {messages.map(([mine, text], index) =>
              mine ? (
                <article className="dcoderen user" key={index}>
                  {text}
                </article>
              ) : (
                <article className="reply" key={index}>
                  <Markdown
                    components={{
                      img: () => null,
                      a: ({ children }) => <span>{children}</span>,
                    }}
                  >
                    {text}
                  </Markdown>
                </article>
              ),
            )}
            {busy && <small>Replying…</small>}
            <div ref={bottom} />
          </section>
          <form
            className="dinput"
            onSubmit={(event) => {
              event.preventDefault();
              if (!busy && draft.trim()) void run(() => send(page.chat.id));
            }}
          >
            <AvatarFace mood={busy ? "thinking" : "idle"} />
            <textarea
              aria-label="Message"
              rows={Math.min(5, draft.split("\n").length)}
              value={draft}
              onChange={(event) => edit(event.target.value)}
              placeholder="Message Thingy"
            />
            <button
              className="dsend"
              aria-label="Send"
              disabled={busy || !draft.trim()}
            >
              <ArrowUp size={21} />
            </button>
          </form>
        </>
      )}
    </main>
  );
}
const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
