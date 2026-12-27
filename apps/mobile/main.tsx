import {
  Fragment,
  memo,
  useState,
  useEffect,
  useLayoutEffect,
  useRef,
  useCallback,
} from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import {
  Welcome,
  type Suggestions,
} from "../desktop/src/chat/welcome-content.tsx";
import { AvatarFace } from "../desktop/src/ui/avatar.tsx";
import {
  normalizeBotColor,
  type Bot,
} from "../desktop/src/lists/bots-state.ts";
import { Check, ChevronRight, Copy, Pencil } from "lucide-react";
import {
  editConsequence,
  PromptEditorView,
} from "../desktop/src/chat/prompt-editor-view.tsx";
import { writeClipboard } from "../desktop/src/ui/parts.ts";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkBreaks from "remark-breaks";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Setup, LinkDevice, invite, type Invitation } from "./pairing";
import { Notifications } from "./notifications";
import { Drawer, Header, Sidebar, type Chat } from "./navigation";
import { Settings } from "./settings";
import type { Routine } from "./routines";
import { routineWhen } from "../desktop/src/lists/schedule-state.ts";
import type { ListedModel as Model } from "../desktop/src/settings/models-state.ts";
import { Page, Sheet } from "./ui";
import "./style.css";

import {
  canEdit,
  stopped,
  useThreads,
  type Message,
  type Source,
} from "./threads";
import { Decision } from "./decisions";
import { LiveLineView } from "../desktop/src/chat/turn-heading-view.tsx";
import { Composer, type ModelDefaults } from "./composer";
import { PictureViewer } from "./media";
import { Assets, Replies, SentResults } from "./sent";
import { StarterButton } from "./starter";
import { dollars } from "./dollars";
import { ProviderAccounts } from "../desktop/src/settings/provider-accounts.tsx";
import type {
  ProviderAuthStatus,
  ModelProviderAuth,
} from "../desktop/src/settings/models-state.ts";
import { Workspace, type ListPage, type WorkPage } from "./workspace";
import { Block } from "./cards";
import { Steps } from "./steps";
import { Sources } from "../desktop/src/chat/sources-view.tsx";
import { sourceSite } from "../desktop/src/ui/format.ts";
import { ICONS } from "../desktop/src/ui/icons.tsx";
import type { ChatBody } from "../desktop/src/ui/turn.ts";
import {
  followEnd,
  moveLog,
  releaseClick,
  unfollowEnd,
} from "../desktop/src/ui/followend.ts";
import { atBottom, followsAfterScroll } from "../desktop/src/chat/logscroll.ts";

const clock = new Intl.DateTimeFormat(undefined, {
  hour: "numeric",
  minute: "2-digit",
});
function ChatTime({ at }: { at: number | null }) {
  if (!at) return null;
  const date = new Date(at);
  return (
    <time className="dmessage-time" dateTime={date.toISOString()}>
      {clock.format(date)}
    </time>
  );
}
function CopyAction({ kind }: { kind: "code" | "reply" }) {
  const [status, setStatus] = useState<"Copy" | "Copied" | "Copy failed">(
    "Copy",
  );
  const timer = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );

  async function copy(button: HTMLButtonElement) {
    const source =
      kind === "code"
        ? button.parentElement?.querySelector("pre")?.textContent
        : button.closest("article")?.querySelector<HTMLElement>(".dreplytext")
            ?.innerText;
    try {
      if (!source) throw new Error("Empty selection");
      await writeClipboard(kind === "code" ? source : source.trim());
      setStatus("Copied");
    } catch {
      setStatus("Copy failed");
    }
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setStatus("Copy"), 1200);
  }

  return (
    <button
      className="dcopy"
      aria-label={status === "Copy" ? `Copy ${kind}` : status}
      onClick={(event) => void copy(event.currentTarget)}
    >
      {status === "Copied" ? <Check size={15} /> : <Copy size={15} />}
      {kind === "reply" && status !== "Copy" && status}
    </button>
  );
}

/// The sent prompt open as a field. It names its text too, so the field
/// closes when another message takes its place in the chat.
type Editing = { chat: string; index: number; text: string };

/// A picture in a message; a tap opens it over the chat. One that is not
/// served over HTTPS, or does not load, leaves its description.
function Picture({ src, alt }: { src?: string | Blob; alt?: string }) {
  const [broken, setBroken] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  if (typeof src !== "string" || !/^https:\/\//i.test(src) || broken === src)
    return <span>{alt}</span>;
  return (
    <>
      <img
        src={src}
        alt={alt ?? ""}
        onClick={(event) => {
          if (!event.currentTarget.closest("a")) setOpen(true);
        }}
        onError={() => setBroken(src)}
      />
      {open && (
        <PictureViewer
          src={src}
          title={alt || new URL(src).hostname}
          link={src}
          close={() => setOpen(false)}
        />
      )}
    </>
  );
}

/// The sites a reply used, as chips.
const SourceChips = memo(function SourceChips({
  sources,
  open,
}: {
  sources: Source[] | null;
  open: (url: string) => void;
}) {
  const shown = (sources ?? [])
    .filter((s) => /^https?:\/\//i.test(s.url))
    .map((s) => ({ ...s, site: sourceSite(s.url) }))
    .filter((s) => s.site);
  if (!shown.length) return null;
  return (
    <div className="dsources" aria-label="Sources">
      <Sources items={shown} open={open} />
    </div>
  );
});

const MessageBody = memo(function MessageBody({
  message: [mine, text, at, steps],
  sources,
  openSource,
  chat,
  index,
  editable,
  edit,
  action,
  streaming,
  onError,
}: {
  message: Message;
  /// The pages the reply used; null leaves them out.
  sources: Source[] | null;
  openSource: (url: string) => void;
  chat: string;
  index: number;
  editable: boolean;
  edit: (target: Editing) => void;
  action: (text: string) => void;
  streaming: boolean;
  onError: (message: string) => void;
}) {
  return (
    <article
      data-index={index}
      className={mine ? "dcoderen user md" : "dcoderen agent md reply"}
    >
      {mine && <b>You</b>}
      <div className={mine ? "said" : "dreplytext"}>
        <Markdown
          remarkPlugins={
            mine
              ? [remarkGfm, remarkMath, remarkBreaks]
              : [remarkGfm, remarkMath]
          }
          rehypePlugins={[[rehypeKatex, { output: "mathml", maxSize: 10 }]]}
          components={{
            pre: ({ children }) => (
              <>
                {!mine && (
                  <Block action={action} streaming={streaming}>
                    {children}
                  </Block>
                )}
                <div className="code-block">
                  <pre>{children}</pre>
                  <CopyAction kind="code" />
                </div>
              </>
            ),
            img: Picture,
            a: ({ href, children }) =>
              href && /^https?:\/\//i.test(href) ? (
                <a
                  href={href}
                  onClick={(event) => {
                    event.preventDefault();
                    void openUrl(href).catch(() =>
                      onError("Could not open link."),
                    );
                  }}
                >
                  {children}
                </a>
              ) : (
                <span>{children}</span>
              ),
          }}
        >
          {dollars(text)}
        </Markdown>
      </div>
      {mine ? (
        <div className="promptacts">
          {editable && (
            <button
              className="dcopy"
              aria-label="Edit message"
              onClick={() => edit({ chat, index, text })}
            >
              <Pencil size={14} />
            </button>
          )}
          <ChatTime at={at} />
        </div>
      ) : (
        <>
          <SentResults steps={steps} />
          <SourceChips sources={sources} open={openSource} />
          <div className="dreplyacts">
            <ChatTime at={at} />
            <CopyAction kind="reply" />
          </div>
        </>
      )}
    </article>
  );
});

type Panel =
  | { kind: "workspace"; page: WorkPage; from: "chat" | "settings" }
  | {
      kind: "list";
      page: ListPage;
      /** What the screen opens on, in place of its list. */
      at: "new" | "routine" | null;
      from: "chat" | "settings";
    }
  | { kind: "invite"; invitation: Invitation };
/// Retry for a turn that others follow: they go, so it asks first.
const MODELS = "models";

/// The models as last read, so the composer names the right one at once.
function savedModels(): { models: Model[]; defaults: ModelDefaults | null } {
  try {
    const saved = JSON.parse(localStorage.getItem(MODELS) ?? "null");
    return {
      models: Array.isArray(saved?.models) ? saved.models : [],
      defaults:
        typeof saved?.defaults?.model === "string" ? saved.defaults : null,
    };
  } catch {
    return { models: [], defaults: null };
  }
}

function RetryOver({ retry }: { retry: () => void }) {
  const [asked, ask] = useState(false);
  return (
    <>
      <button className="dbtn" onClick={() => ask(true)}>
        Retry
      </button>
      {asked && (
        <Sheet label="Retry?" close={() => ask(false)}>
          <p>
            Retry sends only the text and replaces this turn and all later
            messages.
          </p>
          <div className="acts">
            <button className="dbtn" onClick={() => ask(false)}>
              Cancel
            </button>
            <button
              className="dbtn pri"
              onClick={() => {
                ask(false);
                retry();
              }}
            >
              Confirm retry
            </button>
          </div>
        </Sheet>
      )}
    </>
  );
}

const isList = (page: WorkPage | ListPage): page is ListPage =>
  ["Bots", "Memories", "Routines", "Skills", "Apps", "Webhooks"].includes(page);
/// How near the top of the log, in pixels, older messages load, as in Beep.
const NEAR_TOP = 900;
function suggest() {
  return invoke<Suggestions>("suggestions");
}
function App() {
  const [chat, setChat] = useState<Chat | null>(null);
  const [panel, setPanel] = useState<Panel | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [drawer, setDrawer] = useState(false);
  const close = useCallback(() => setDrawer(false), []);
  const [bots, setBots] = useState<Bot[]>([]);
  const [routines, setRoutines] = useState<Routine[]>([]);
  const routine = routines.find((r) => r.chat_id === chat?.id);
  const [auth, setAuth] = useState<ProviderAuthStatus | null>(null);
  const [connecting, setConnecting] = useState<ModelProviderAuth | null>(null);
  const [authError, failAuth] = useState<string | null>(null);
  async function authorize(
    provider: ModelProviderAuth,
    change: () => Promise<ProviderAuthStatus>,
  ) {
    if (connecting) return;
    setConnecting(provider);
    failAuth(null);
    try {
      setAuth(await change());
      void refresh();
    } catch (error) {
      failAuth(String(error));
    } finally {
      setConnecting(null);
    }
  }
  const providers = auth && (
    <div className="mobile-providers">
      <ProviderAccounts
        status={auth}
        busy={connecting}
        error={authError}
        openUsage={(url) => {
          if (url.startsWith("https://")) void openUrl(url);
        }}
        connect={(provider) =>
          void authorize(provider, () =>
            invoke("connect_provider_auth", { provider }),
          )
        }
        disconnect={(provider) =>
          void authorize(provider, () =>
            invoke("disconnect_provider_auth", { request: { provider } }),
          )
        }
        allowChat={(allowed) =>
          void authorize("open_router", () =>
            invoke("set_openrouter_chat", { allowed }),
          )
        }
      />
    </div>
  );
  const [models, setModels] = useState(() => savedModels().models);
  const [defaults, setDefaults] = useState(() => savedModels().defaults);
  useEffect(() => {
    if (!models.length && !defaults) return;
    localStorage.setItem(MODELS, JSON.stringify({ models, defaults }));
  }, [models, defaults]);

  const [items, setItems] = useState<Chat[]>([]);
  const [linked, setLinked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const threads = useThreads(
    refresh,
    chat?.id ?? null,
    () => void removed(),
    relist,
  );
  const thread = chat ? threads.threads.get(chat.id) : null;
  const messages = thread?.messages ?? [];
  const progress = thread?.progress ?? null;
  // Steps of the running reply that its message does not show yet.
  const drawn = new Set(messages.at(-1)?.[3].map((step) => step.call_id));
  const ownSteps = (thread?.steps ?? []).filter((s) => !drawn.has(s.call_id));
  /// The prompt a failed turn answers.
  const failed = messages.findLastIndex((m) => m[0]);
  const draft = thread?.draft ?? "";
  const sendCard = useCallback(
    (text: string) => {
      if (thread) threads.submit(thread, text, false);
    },
    [thread],
  );
  const openSource = useCallback((url: string) => {
    void openUrl(url).catch(() => setError("Could not open source"));
  }, []);
  const conversation = useRef<HTMLDivElement>(null);
  const log = useRef<ChatBody>(null);
  /// The log as last seen, to keep the reader's place when older messages
  /// come in above it.
  const seen = useRef({ chat: "", height: 0 });
  /// Whether the reader scrolled up, so the log does not follow new text.
  const [away, setAway] = useState(false);
  const streaming = useRef(false);
  useLayoutEffect(() => {
    streaming.current = !!progress;
  });
  const showLog = useCallback((el: ChatBody) => {
    log.current = el;
    followEnd(el, {
      streaming: () => streaming.current,
      leftEnd: () => setAway(true),
      glides: () => false,
    });
    setAway(false);

    return () => {
      unfollowEnd(el);
      log.current = null;
    };
  }, []);
  function toEnd() {
    setAway(false);
    const el = log.current;
    if (!el) return;

    releaseClick(el);
    el.stuck = true;
    moveLog(el, el.scrollHeight);
  }
  const [unlinked, setUnlinked] = useState(false);
  const [listState, setListState] = useState<"loading" | "ready" | "offline">(
    "loading",
  );

  const [opening, setOpening] = useState(false);
  const [finding, setFinding] = useState(false);
  const revision = useRef(0);
  /// The open chat the user marked unread: left so until they open a chat.
  const [held, hold] = useState<string | null>(null);
  useEffect(() => {
    const open = items.find((c) => c.id === chat?.id);
    if (!open?.unread || held === open.id) return;
    if (document.visibilityState !== "visible") return;
    setItems((rows) =>
      rows.map((c) => (c.id === open.id ? { ...c, unread: false } : c)),
    );
    // A server too old to know marks nothing unread either.
    void invoke("read_chat", { request: { id: open.id } }).catch(() => {});
  }, [chat?.id, items, held]);
  const bot = bots.find((b) => b.id === chat?.bot_id) ?? null;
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
  async function removed() {
    const gone = await invoke<boolean>("removed").catch(() => false);
    if (gone !== true) return;
    revision.current++;
    await threads.wipe();
    localStorage.removeItem(MODELS);
    setModels([]);
    setDefaults(null);
    setItems([]);
    setBots([]);
    setRoutines([]);
    setPanel(null);
    setDrawer(false);
    setChat(null);
    setUnlinked(true);
    setError("This device was removed from the account.");
  }
  async function relist() {
    const current = revision.current;
    const chats = await invoke<Chat[] | null>("chats").catch(() => null);
    if (chats && current === revision.current) setItems(chats);
  }
  /// The next try after a read that failed, and how many failed in a row.
  const retry = useRef({ timer: 0, failed: 0 });
  function retryLater() {
    window.clearTimeout(retry.current.timer);
    const wait = Math.min(2000 * 2 ** retry.current.failed++, 30_000);
    retry.current.timer = window.setTimeout(() => {
      if (!document.hidden) void refresh();
    }, wait);
  }
  async function refresh() {
    const current = ++revision.current;
    window.clearTimeout(retry.current.timer);
    setListState((state) => (state === "offline" ? state : "loading"));
    const chats = await invoke<Chat[] | null>("chats").catch(() => null);
    if (current !== revision.current) return;
    if (!chats) {
      setListState("offline");
      retryLater();
      await removed();
      return;
    }
    setItems(chats);
    setListState("ready");
    void threads.listed(chats);
    void threads.questions();

    const read = await Promise.all([
      invoke<ProviderAuthStatus>("provider_auth", { request: {} })
        .then((value) => {
          if (
            current === revision.current &&
            typeof value?.can_change === "boolean"
          )
            setAuth(value);
          return true;
        })
        .catch(() => false),
      invoke<Routine[]>("routines")
        .then((data) => {
          setRoutines(data ?? []);
          return true;
        })
        .catch(() => false),
      invoke<Bot[]>("bots")
        .then((data) => {
          setBots(data);
          return true;
        })
        .catch(() => false),
      invoke<{ models: Model[]; choices?: Model[] }>("models")
        .then((m) => {
          setModels(m.models ?? m.choices ?? []);
          return true;
        })
        .catch(() => false),
      readDefaults(),
    ]);
    if (current !== revision.current) return;
    if (read.every(Boolean)) retry.current.failed = 0;
    // A server too old to know one of these never answers it.
    else if (retry.current.failed < 5) retryLater();
  }
  /// The model and thinking a chat starts with. False when it was not read.
  async function readDefaults() {
    try {
      const owner = await invoke<{
        chat: ModelDefaults;
        jobs: { job: string; setting: ModelDefaults }[];
      }>("owner_models", { request: {} });
      if (owner?.chat)
        setDefaults(
          owner.jobs.find((job) => job.job === "chat")?.setting ?? owner.chat,
        );
      return true;
    } catch {
      return false;
    }
  }
  // They change in Settings and with the connected providers.
  const atChat = panel === null;
  useEffect(() => {
    if (atChat && auth) void readDefaults();
  }, [atChat, auth?.chatgpt_connected, auth?.openrouter_connected]);
  // Back in the app or on the network: what failed is read again at once.
  const again = useRef(() => {});
  again.current = () => {
    if (document.hidden || !retry.current.failed) return;
    retry.current.failed = 0;
    void refresh();
  };
  useEffect(() => {
    const now = () => again.current();
    document.addEventListener("visibilitychange", now);
    window.addEventListener("online", now);
    return () => {
      document.removeEventListener("visibilitychange", now);
      window.removeEventListener("online", now);
      window.clearTimeout(retry.current.timer);
    };
  }, []);
  async function home(paired: boolean) {
    const { fresh, cached } = await threads.restore();
    setItems(cached);
    if (fresh) await open(fresh, true);
    else await start(null);
    if (paired) setLinked(true);
    void refresh();
  }
  async function restore() {
    if (await invoke<boolean>("is_linked")) await home(false);
    else setUnlinked(true);
  }
  useEffect(() => {
    void run(restore);
  }, []);
  useEffect(() => {
    if (!linked) return;
    const timer = window.setTimeout(() => setLinked(false), 2200);
    return () => window.clearTimeout(timer);
  }, [linked]);
  // What the user sends comes into view, wherever they were reading.
  const sent = thread?.outbox.at(-1)?.request_id ?? null;
  useLayoutEffect(() => {
    if (sent) toEnd();
  }, [sent]);
  const hidden = thread?.hidden ?? 0;
  const first = thread?.first ?? 0;
  useLayoutEffect(() => {
    const el = log.current;
    if (!el || !chat) return;
    if (el.stuck !== false) moveLog(el, el.scrollHeight);
    else if (seen.current.chat === chat.id) {
      releaseClick(el);
      moveLog(el, el.scrollTop + el.scrollHeight - seen.current.height);
    }
    seen.current = { chat: chat.id, height: el.scrollHeight };
    // A few short turns may not fill the screen, so there is nothing to scroll.
    if (thread && messages.length && el.scrollHeight <= el.clientHeight)
      void threads.older(thread);
  }, [chat?.id, hidden, first, messages.length > 0]);
  const hasMessages = messages.length > 0;
  useEffect(() => {
    const view = window.visualViewport;
    if (!view || !hasMessages) return;

    // The keyboard shrinks the chat, so the newest message slides out of view.
    function stay() {
      const el = log.current;
      if (el && el.stuck !== false) moveLog(el, el.scrollHeight);
    }
    view.addEventListener("resize", stay);
    return () => view.removeEventListener("resize", stay);
  }, [hasMessages]);
  async function open(next: Chat, fresh = false) {
    setOpening(!fresh);
    try {
      await threads.open(next, fresh);
      toEnd();
      setFinding(false);
      setChat(next);
      hold(null);
    } finally {
      setOpening(false);
    }
    close();
    setPanel(null);
  }
  async function start(bot: Bot | null) {
    await open(
      {
        id: await invoke<string>("new_id"),
        title: bot?.name ?? "Thingy",
        bot_id: bot?.id ?? null,
        pinned: false,
        archived: false,
        unread: false,
        updated_at: 0,
      },
      true,
    );
  }
  function swipeNew() {
    void run(async () => {
      await start(null);
      if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
        conversation.current?.animate(
          [
            { transform: "translateX(32%)", opacity: 0 },
            { transform: "translateX(0)", opacity: 1 },
          ],
          { duration: 280, easing: "cubic-bezier(.22,.75,.22,1)" },
        );
      }
    });
  }
  /// Goes back from a panel to where it was opened.
  function leave() {
    setError("");
    setPanel(
      panel && panel.kind !== "invite" && panel.from === "settings"
        ? { kind: "workspace", page: "Settings", from: "chat" }
        : null,
    );
  }
  /// Opens a screen of Settings.
  function visit(page: WorkPage | ListPage) {
    setError("");
    setPanel(
      isList(page)
        ? { kind: "list", page, at: null, from: "settings" }
        : { kind: "workspace", page, from: "settings" },
    );
  }
  function link() {
    void run(async () => {
      const invitation = await invite();
      close();
      setPanel({ kind: "invite", invitation });
    });
  }
  if (!chat && !unlinked)
    return (
      <main className="startup">
        <AvatarFace mood="idle" />
        {error && (
          <>
            <p role="alert">{error}</p>
            <button className="dbtn" onClick={() => void run(restore)}>
              Retry
            </button>
          </>
        )}
      </main>
    );
  if (!chat || !thread)
    return (
      <Setup busy={busy} error={error} run={run} connected={() => home(true)} />
    );
  if (panel?.kind === "workspace")
    return (
      <main className="cwin">
        {error && (
          <aside role="alert" className="derr">
            {error}
          </aside>
        )}
        <Workspace
          providers={providers}
          run={run}
          busy={busy}
          key={panel.page}
          page={panel.page}
          back={leave}
          show={visit}
          link={link}
          open={async (id, title, text) => {
            const next = items.find((c) => c.id === id) ?? {
              id: id ?? (await invoke<string>("new_id")),
              title,
              bot_id: null,
              pinned: false,
              archived: false,
              unread: false,
              updated_at: id ? Date.now() : 0,
            };
            await open(next, !id);
            const target = threads.threads.get(next.id);
            if (text && target)
              threads.change(target, {
                draft: [target.draft, text].filter(Boolean).join("\n"),
              });
          }}
        />
      </main>
    );
  if (panel)
    return (
      <main className="cwin">
        {error && (
          <aside role="alert" className="derr">
            {error}
          </aside>
        )}
        {panel.kind === "invite" ? (
          <Page title="Link a device" back={leave} busy={busy}>
            <LinkDevice
              invitation={panel.invitation}
              again={link}
              connected={async () => {
                leave();
                await refresh();
              }}
            />
          </Page>
        ) : (
          <Settings
            key={panel.page}
            page={panel.page}
            back={leave}
            routine={panel.at === "routine" ? (routine?.id ?? null) : null}
            creating={panel.at === "new"}
            bots={bots}
            models={models}
            busy={busy}
            run={run}
            refresh={async () => {
              await refresh();
            }}
            changeBots={(next) => {
              setBots(next);
              if (chat.bot_id && !next.some((b) => b.id === chat.bot_id))
                setChat({ ...chat, bot_id: null });
            }}
            openChat={(id, title, bot_id) =>
              open({
                id,
                title,
                bot_id,
                pinned: false,
                archived: false,
                unread: false,
                updated_at: 0,
              })
            }
            start={start}
          />
        )}
      </main>
    );
  return (
    <main className="cwin">
      {linked && (
        <div className="linked" role="status">
          <Check size={22} strokeWidth={3} />
          Device linked
        </div>
      )}
      <div className="workspace">
        <Drawer
          newChat={busy || draft.length > 0 ? null : swipeNew}
          visible={drawer}
          setVisible={setDrawer}
          close={close}
        >
          <Sidebar
            workspace={(page) => {
              close();
              setError("");
              setPanel({ kind: "workspace", page, from: "chat" });
            }}
            listState={listState}
            opening={opening}
            deleted={async (id) => {
              revision.current++;
              setItems((rows) => rows.filter((c) => c.id !== id));
              threads.forget(id);
              if (chat.id === id) await start(null);
            }}
            current={chat}
            chats={[
              ...Array.from(threads.local.values()).filter(
                (c) =>
                  !items.some((item) => item.id === c.id) && c.id !== chat.id,
              ),
              ...items,
            ]}
            bots={bots}
            busy={busy}
            activity={(id) => {
              const t = threads.threads.get(id);
              return threads.waiting.has(id) || t?.question
                ? "Needs input"
                : t?.progress || threads.running.has(id)
                  ? threads.scheduled.has(id)
                    ? "Running routine"
                    : "Running"
                  : (t?.error && "Check message") ||
                    (t?.draft && "Draft") ||
                    "";
            }}
            close={close}
            open={(next) => void run(() => open(next))}
            start={(b) => void run(() => start(b))}
            newBot={() => {
              close();
              setError("");
              setPanel({ kind: "list", page: "Bots", at: "new", from: "chat" });
            }}
            refresh={() =>
              void run(async () => {
                await refresh();
              })
            }
            changed={(next) => {
              if (next.id === chat.id) hold(next.unread ? next.id : null);
              setItems((rows) =>
                rows.map((c) => (c.id === next.id ? next : c)),
              );
              if (next.id === chat.id) setChat(next);
            }}
          />
        </Drawer>
        <div className="conversation" ref={conversation}>
          <Header
            title={chat.title || bot?.name || "Thingy"}
            bot={bot}
            find={
              messages.length
                ? () => {
                    // Find looks through every message held, so all are drawn.
                    thread.hidden = 0;
                    setFinding((on) => !on);
                  }
                : null
            }
            busy={busy}
            show={() => setDrawer(true)}
            start={() => void run(() => start(null))}
          >
            <Notifications
              notices={threads.notices}
              visit={(item, reply) =>
                run(async () => {
                  const next = items.find((c) => c.id === item.id) ??
                    threads.threads.get(item.id)?.chat ?? {
                      id: item.id,
                      title: item.title,
                      updated_at: item.at,
                      pinned: false,
                      archived: false,
                      unread: false,
                      bot_id: null,
                    };
                  await open(next);
                  const target = threads.threads.get(item.id);
                  if (reply && target) threads.submit(target, reply, false);
                })
              }
            />
          </Header>
          {error && (
            <aside role="alert" className="derr">
              {error}
            </aside>
          )}
          {routine && (
            <button
              className="dbtn routine-link"
              aria-label={"Manage routine " + routine.label}
              onClick={() =>
                setPanel({
                  kind: "list",
                  page: "Routines",
                  at: "routine",
                  from: "chat",
                })
              }
            >
              {routine.label} ·{" "}
              {routine.enabled ? routineWhen(routine.schedule) : "Paused"}
            </button>
          )}
          {listState === "loading" && !progress && items.length === 0 && (
            <div role="status" className="work-status">
              Loading chats…
            </div>
          )}
          {listState === "offline" && (
            <aside role="status">
              Couldn’t load chats.{" "}
              <button
                className="dbtn"
                disabled={busy}
                onClick={() => void run(refresh)}
              >
                Retry
              </button>
            </aside>
          )}
          {localStorage.getItem("notify") !== "off" &&
            items
              .filter(
                (c) =>
                  c.id !== chat.id &&
                  (threads.waiting.has(c.id) ||
                    threads.threads.get(c.id)?.question),
              )
              .slice(0, 1)
              .map((c) => (
                <button
                  key={c.id}
                  className="attention"
                  onClick={() => void run(() => open(c))}
                >
                  <i />
                  <span>
                    <b>{c.title || "Untitled"}</b>
                    <small>Needs your input</small>
                  </span>
                  <ChevronRight size={18} />
                </button>
              ))}
          <section
            className="thread"
            ref={showLog}
            onScroll={(event) => {
              const el: ChatBody = event.currentTarget;
              seen.current = { chat: chat.id, height: el.scrollHeight };
              // A finger is never exact: near the end is at the end.
              el.stuck =
                atBottom(el) ||
                followsAfterScroll(el.stuck !== false, el.top ?? 0, el);
              el.top = el.scrollTop;
              setAway(!el.stuck);
              if (el.scrollTop < NEAR_TOP && !el.stuck)
                void threads.older(thread);
            }}
          >
            {messages.length === 0 &&
              !busy &&
              !thread.outbox.length &&
              !progress &&
              !thread.question &&
              (auth?.needs_setup ? (
                providers
              ) : (
                <Welcome
                  bot={bot}
                  suggest={suggest}
                  send={sendCard}
                  starter={(starter) => (
                    <StarterButton
                      key={starter.prompt}
                      starter={starter}
                      send={sendCard}
                      edit={(text) =>
                        threads.change(thread, {
                          draft: [thread.draft, text]
                            .filter(Boolean)
                            .join("\n"),
                        })
                      }
                    />
                  )}
                />
              ))}
            {(hidden > 0 || thread.page?.more) && (
              <button
                className="dbtn"
                disabled={thread.loadingOlder || (!hidden && !!progress)}
                onClick={() => {
                  if (log.current) log.current.stuck = false;
                  setAway(true);
                  void threads.older(thread);
                }}
              >
                {thread.loadingOlder ? "Loading…" : "Load older messages"}
              </button>
            )}
            {messages.map((message, index) => {
              if (index < hidden) return null;
              const last = index === messages.length - 1;
              const stop = stopped(thread, index);
              const retry =
                stop?.prompt &&
                !progress &&
                !thread.question &&
                !thread.outbox.length;
              const open =
                editing?.chat === chat.id &&
                editing.index === index &&
                editing.text === message[1] &&
                message[0];
              const rest = open ? messages.slice(index) : [];
              const at = message[2] ?? 0;
              const assets = thread.assets.get(at) ?? [];
              // A reply's sources are kept with its prompt.
              const sources = message[0]
                ? null
                : (thread.sources.get(messages[index - 1]?.[2] ?? at) ?? null);
              const body =
                !open &&
                (message[0] || !!(stop ? stop.text : message[1].trim()));
              // A routine's name heads its run; nobody said it.
              if (!message[0] && message[2] && thread.scheduled.has(message[2]))
                return (
                  <div key={first + index} className="dsystem" role="separator">
                    {message[1]}
                  </div>
                );
              return (
                <Fragment key={first + index}>
                  {open && (
                    <PromptEditorView
                      sent={message[1]}
                      note={editConsequence({
                        later: rest.filter((row) => row[0]).length > 1,
                        acted: rest.some((row) => row[3].length > 0),
                      })}
                      locked={!canEdit(thread, index)}
                      returnSends={false}
                      send={(text) => threads.edit(thread, index, text)}
                      close={() => setEditing(null)}
                      cancel={() => setEditing(null)}
                    />
                  )}
                  {message[3].length > 0 && (
                    <Steps
                      steps={message[3]}
                      calls={thread.calls}
                      running={!!progress && last}
                    />
                  )}
                  {body && (
                    <MessageBody
                      sources={sources}
                      openSource={openSource}
                      chat={chat.id}
                      index={index}
                      editable={canEdit(thread, index)}
                      edit={setEditing}
                      message={
                        stop
                          ? [false, stop.text, message[2], message[3]]
                          : message
                      }
                      streaming={!!progress && last}
                      action={sendCard}
                      onError={setError}
                    />
                  )}
                  {stop && (
                    <div className="actions stopped">
                      <small>{stop.reason}</small>
                      {retry &&
                        (index < messages.length - 1 ||
                        thread.assets.has(stop.prompt?.[2] ?? 0) ? (
                          <RetryOver
                            retry={() => void threads.rerun(thread, index)}
                          />
                        ) : (
                          <button
                            className="dbtn"
                            onClick={() => void threads.rerun(thread, index)}
                          >
                            Retry
                          </button>
                        ))}
                    </div>
                  )}
                  {!body && !message[0] && (
                    <>
                      <SentResults steps={message[3]} />
                      <SourceChips sources={sources} open={openSource} />
                    </>
                  )}
                  <Assets assets={assets} mine={message[0]} />
                  {last && !progress && !message[0] && !thread.question && (
                    <Replies steps={message[3]} send={sendCard} />
                  )}
                </Fragment>
              );
            })}
            {thread.savingError && (
              <aside role="alert">
                Storage unavailable. Keep this chat open to preserve your draft.
              </aside>
            )}
            {thread.error && (
              <aside className="derr" role="alert">
                {thread.error}
              </aside>
            )}
            {thread.outbox.map((p, i) =>
              thread.sending === p.request_id ? null : thread.steering ===
                p.request_id ? (
                <div className="queued" key={p.request_id}>
                  <small>Sending into reply…</small>
                  <p>{p.message}</p>
                </div>
              ) : (
                <div className="queued" key={p.request_id}>
                  <small>
                    {!progress && !i && p.attempted
                      ? "Check delivery"
                      : "Queued"}
                  </small>
                  <p>{p.message}</p>
                  {p.files.map((f) => f.name).join(", ")}
                  <div className="actions">
                    {!progress && !i && !thread.question && (
                      <button onClick={() => void threads.retry(thread)}>
                        {p.attempted ? "Retry" : "Send queued message"}
                      </button>
                    )}
                    <button
                      onClick={() =>
                        threads.change(thread, {
                          draft: [thread.draft, p.message]
                            .filter(Boolean)
                            .join("\n"),
                          files: [...thread.files, ...p.files],
                          outbox: thread.outbox.filter((q) => q !== p),
                        })
                      }
                    >
                      Move to draft
                    </button>
                    <button
                      onClick={() =>
                        threads.change(thread, {
                          outbox: thread.outbox.filter((q) => q !== p),
                        })
                      }
                    >
                      Discard
                    </button>
                  </div>
                </div>
              ),
            )}
            {thread.question && (
              <Decision
                key={thread.question.text.query_id}
                id={chat.id}
                question={thread.question}
                answered={(id, queryId) =>
                  threads.answered(thread, id, queryId)
                }
              />
            )}
            {progress && ownSteps.length > 0 && (
              <>
                <Steps steps={ownSteps} calls={thread.calls} running />
                <SentResults steps={ownSteps} />
              </>
            )}
            {thread.failure && !progress && (
              <div className="derrcard" role="alert">
                <b>The turn did not finish</b>
                <span>{thread.failure}</span>
                {failed >= 0 && canEdit(thread, failed) && (
                  <button
                    className="dbtn"
                    onClick={() =>
                      void run(() =>
                        threads.edit(thread, failed, messages[failed][1]),
                      )
                    }
                  >
                    Retry
                  </button>
                )}
              </div>
            )}
            {progress && thread.live && !thread.question && (
              <div className="live-line">
                {threads.scheduled.has(chat.id) && (
                  <span className="live-of">
                    {threads.scheduled.get(chat.id)}
                  </span>
                )}
                <LiveLineView value={thread.live} />
              </div>
            )}
            {opening && (
              <div role="status" className="work-status">
                Loading chat…
              </div>
            )}
          </section>
          {away && (
            <div className="latest-spot">
              <button className="dbtn dlatest" onClick={toEnd}>
                <span className="down">{ICONS.chev}</span>
                Latest
              </button>
            </div>
          )}
          <Composer
            auth={auth}
            key={chat.id}
            t={thread}
            threads={threads}
            bot={bot}
            models={models}
            defaults={defaults}
            busy={busy}
            finding={finding}
            closeFind={() => setFinding(false)}
          />
        </div>
      </div>
    </main>
  );
}
const dark = matchMedia("(prefers-color-scheme: dark)");
function applyTheme() {
  const mode = localStorage.getItem("appearance");
  const night = mode === "dark" || (mode !== "light" && dark.matches);
  document.documentElement.dataset.skin = night ? "classic" : "classic-light";
  document.documentElement.style.colorScheme = night ? "dark" : "light";
}
applyTheme();
window.addEventListener("appearance", applyTheme);
dark.addEventListener("change", applyTheme);
// Android's keyboard covers part of the page: keep the header and composer in what is left.
function fitKeyboard() {
  const view = window.visualViewport;
  if (!view) return;

  const style = document.documentElement.style;
  style.setProperty("--view-height", view.height + "px");
  style.setProperty("--view-top", view.offsetTop + "px");
}
if (/Android/.test(navigator.userAgent)) {
  fitKeyboard();
  window.visualViewport?.addEventListener("resize", fitKeyboard);
  window.visualViewport?.addEventListener("scroll", fitKeyboard);
}
const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
