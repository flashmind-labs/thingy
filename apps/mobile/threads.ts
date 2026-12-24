import {
  fetchPage,
  flatten,
  savePage,
  writeSnapshot,
  snapshot,
  snapshotIds,
  savedChats,
  saveChats,
  dropChat,
  clearCache,
  type Page,
} from "./history";
import { route } from "../desktop/src/chat/queue-state.ts";
import { EDIT_LOCKED } from "../desktop/src/chat/prompt-editor-view.tsx";
import { Channel, invoke } from "@tauri-apps/api/core";
import { get, set, del, delMany, entries, keys } from "idb-keyval";
import { useRef, useReducer, useEffect } from "react";
import {
  endTool,
  heldUp,
  liveLine,
  noHoldups,
  startTool,
  think,
  write,
  type LiveLine,
  type TurnStep,
} from "../desktop/src/chat/turn-steps-state.ts";
import type { ThinkingLevel } from "../desktop/src/chat/thinking-state.ts";
import { useNotifications } from "./notifications";
import {
  completed as replyReady,
  resolved,
  waiting as needsInput,
} from "../desktop/src/center/notices-state.ts";
import type { Chat } from "./navigation";

export type Step = {
  name: string;
  call_id: string;
  output: string;
  success: boolean;
  /// It started and has no result yet.
  pending?: true;
};
/// What a chat's tool calls showed while they ran and were called with, by
/// call id; `args` is null until the server lists them.
export type Calls = ReadonlyMap<string, { label: string; args: string | null }>;
type ToolDetails = {
  labels: Record<string, string>;
  arguments: Record<string, string>;
};
/// The messages a chat draws when it opens, and adds as the reader scrolls up.
const DRAWN = 20;
export type Source = { title: string; url: string };
export type Message = [
  mine: boolean,
  text: string,
  at: number | null,
  steps: Step[],
];
export function stopped(t: Thread, index: number) {
  const message = t.messages[index];
  if (!message || message[0]) return null;
  const text = message[1].trimEnd();
  for (const reason of ["Stopped", "Cut off by a server restart"]) {
    const note = "_" + reason + "_";
    if (!text.endsWith(note)) continue;
    // A reply may include several assistant entries. Never retry across a routine.
    let start = index - 1;
    while (start >= 0) {
      const row = t.messages[start];
      if (!row || row[0] || (row[2] !== null && t.scheduled.has(row[2]))) break;
      start--;
    }
    const prompt = t.messages[start];
    return {
      reason,
      text: text.slice(0, -note.length).trimEnd(),
      start,
      prompt: prompt?.[0] ? prompt : null,
    };
  }
  return null;
}

/// Whether the prompt at `index` can be edited and sent again.
export function canEdit(t: Thread, index: number) {
  const row = t.messages[index];
  return (
    !!row?.[0] &&
    (row[2] === null || !t.scheduled.has(row[2])) &&
    !t.progress &&
    !t.question &&
    !t.outbox.length
  );
}

/// The server's time for the prompt at `index` of `shown`, or null when the
/// server never kept it. A prompt sent just now carries the phone's own time,
/// so the prompts are matched by their words, counted from the newest.
/// "changed" when the two do not hold the same prompts from there on.
export function savedPrompt(
  saved: Message[],
  shown: Message[],
  index: number,
): number | null | "changed" {
  const later = shown.slice(index).filter((row) => row[0]);
  const lost = later[0]?.[2] === null;
  const expected = lost ? later.slice(1) : later;
  const kept = saved
    .filter((row) => row[0])
    .slice(-expected.length || Infinity);
  if (
    kept.length !== expected.length ||
    kept.some((row, i) => row[1] !== expected[i]?.[1])
  )
    return "changed";
  if (lost) return expected.length ? "changed" : null;
  return kept[0]?.[2] ?? "changed";
}

export function canSteer(t: Thread, attached: boolean) {
  return (
    route({
      running: !!t.progress,
      runId: !!t.runId,
      approval: !!t.question,
      steerable: t.steer && !t.question ? "all" : "none",
      attached,
    }) === "steer"
  );
}

export type Attachment = { name: string; mime: string; data: string };

/// `attachments` as the app's commands take them: images as data URIs, other
/// files as their bytes in base64.
function uploadsOf(attachments: Attachment[]) {
  return {
    images: attachments
      .filter((a) => a.mime.startsWith("image/"))
      .map((a) => a.data),
    files: attachments
      .filter((a) => !a.mime.startsWith("image/"))
      .map((a) => ({ ...a, data: a.data.slice(a.data.indexOf(",") + 1) })),
  };
}

export type Asset = { id: string; mime: string; name: string; size?: number };
type Approval = Omit<
  import("../desktop/src/chat/approvals.ts").Asking,
  "query_id"
>;
type Waiting = { approval: Approval; query_id: string };
export type History = {
  messages: Message[];
  scheduled: number[];
  pending: Waiting | null;
};
type Pending = { session_id: string; pending: Waiting; resolved: boolean };
export type Question =
  | { kind: "approval"; text: { query_id: string; approval: Approval } }
  | {
      kind: "choice";
      text: {
        run_id: string;
        query_id: string;
        ask: {
          question: string;
          options: { label: string; description: string }[];
          multi_select: boolean;
        };
      };
    }
  | {
      kind: "secret";
      text: {
        run_id: string;
        query_id: string;
        ask: { prompt: string; session: string; command: string; cwd: string };
      };
    };
type ReplyUpdate =
  | Question
  | {
      kind: "text" | "waiting" | "thinking" | "started" | "failed";
      text: string;
    }
  | { kind: "compacting" | "unreachable"; text: boolean }
  | {
      kind: "tool";
      text: { name: string; call_id: string; description: string };
    }
  | { kind: "step"; text: Step }
  | { kind: "sources"; text: Source[] };
type Prompt = {
  attempted: boolean;
  run: string | null;
  message: string;
  request_id: string;
  files: Attachment[];
  model: string | null;
  thinking: ThinkingLevel | null;
};
type Draft = {
  draft: string;
  files: Attachment[];
  model: string;
  thinking: ThinkingLevel | null;
  outbox: Prompt[];
};
type Saved = { chat: Chat; draft: Draft };
export type Thread = Draft & {
  page: Page | null;
  generation: number;
  loadingOlder: boolean;
  steer: (() => void) | null;
  steering: string | null;
  nextRun: string | null;
  sending: string | null;
  chat: Chat;
  messages: Message[];
  scheduled: Set<number>;
  progress: string | null;
  /// The line under the running reply; null while its text says it is alive.
  live: LiveLine | null;
  runId: string | null;
  error: string;
  /// Why the newest turn did not finish, when its run failed.
  failure: string;
  question: Question | null;
  steps: Step[];
  calls: Calls;
  /// How many of the oldest messages held are not drawn yet.
  hidden: number;
  /// The number of the oldest message held. It goes down as older ones
  /// come in front, so each message keeps its own.
  first: number;
  sources: Map<number, Source[]>;
  assets: Map<number, Asset[]>;
  savingError: boolean;
};
const key = (id: string) => "thread-v1/" + id;
const empty = (): Draft => ({
  draft: "",
  files: [],
  model: "",
  thinking: null,
  outbox: [],
});
function create(chat: Chat, draft: Draft): Thread {
  return {
    ...draft,
    chat,
    page: null,
    generation: 0,
    loadingOlder: false,
    steer: null,
    steering: null,
    nextRun: null,
    sending: null,
    messages: [],
    scheduled: new Set(),
    progress: null,
    live: null,
    runId: null,
    error: "",
    failure: "",
    question: null,
    steps: [],
    calls: new Map(),
    hidden: 0,
    first: 0,
    sources: new Map(),
    assets: new Map(),
    savingError: false,
  };
}

/// Reads what the chat's tool calls showed and were called with. The rows
/// show without them until then.
async function toolDetails(t: Thread, redraw: () => void) {
  const unknown = (step: Step) => t.calls.get(step.call_id)?.args == null;
  if (!t.messages.some((m) => m[3].some(unknown))) return;
  const got = await invoke<ToolDetails | null>("tool_details", {
    id: t.chat.id,
  }).catch(() => null);
  if (!got?.labels || !got.arguments) return;
  const calls = new Map(t.calls);
  const ids = new Set([
    ...Object.keys(got.labels),
    ...Object.keys(got.arguments),
  ]);
  for (const id of ids) {
    const known = calls.get(id);
    calls.set(id, {
      label: got.labels[id] ?? known?.label ?? "",
      args: got.arguments[id] ?? known?.args ?? null,
    });
  }
  // One the server kept nothing for is not asked about again.
  for (const message of t.messages)
    for (const { call_id: id, pending } of message[3]) {
      const known = calls.get(id);
      if (!pending && known?.args == null)
        calls.set(id, { label: known?.label ?? "", args: "" });
    }
  t.calls = calls;
  redraw();
}

async function media(t: Thread, redraw: () => void) {
  void toolDetails(t, redraw);
  const request = { session_id: t.chat.id };
  const [files, images, sources] = await Promise.all([
    invoke<{ message: number; files: Asset[] }[]>("session_files", {
      request,
    }).catch(() => []),
    invoke<{ message: number; images: Asset[] }[]>("session_images", {
      request,
    }).catch(() => []),
    invoke<{ message: number; sources: Source[] }[]>("sources", {
      request,
    }).catch(() => []),
  ]);
  t.assets.clear();
  t.sources.clear();
  for (const row of files ?? []) t.assets.set(row.message, row.files);
  for (const row of images ?? [])
    t.assets.set(row.message, [
      ...(t.assets.get(row.message) ?? []),
      ...row.images.map((a) => ({ ...a, name: "Image" })),
    ]);
  for (const row of sources ?? []) t.sources.set(row.message, row.sources);
  redraw();
}

/// The pictures and files the prompt sent at `at` carried, with their bytes.
async function sentFiles(id: string, at: number): Promise<Attachment[]> {
  const request = { session_id: id };
  const [files, images] = await Promise.all([
    invoke<{ message: number; files: Asset[] }[]>("session_files", { request }),
    invoke<{ message: number; images: Omit<Asset, "name">[] }[]>(
      "session_images",
      { request },
    ),
  ]);
  const sent: Asset[] = [
    ...images
      .filter((row) => row.message === at)
      .flatMap((row) => row.images.map((a) => ({ ...a, name: "Image" }))),
    ...files.filter((row) => row.message === at).flatMap((row) => row.files),
  ];
  return Promise.all(
    sent.map(async ({ id, name, mime }) => {
      const raw = await invoke<string>("file_data", { id });
      return { name, mime, data: "data:" + mime + ";base64," + raw };
    }),
  );
}

type ActiveRun = {
  id: string;
  session_id: string;
  status: string;
  scheduled: string | null;
};
/// What the chat does besides a reply, or null once it is done.
export function phase(t: Thread, doing: string | null) {
  t.progress = doing;
  t.live = doing === null ? null : { kind: "working", start: null, doing };
}
/// Runs `work` one at a time. Calls that come while it runs make it run once
/// more after, so none is lost and none piles up.
function onceAtATime(work: () => Promise<void>) {
  let busy = false;
  let again = false;
  return async () => {
    again = true;
    if (busy) return;
    busy = true;
    try {
      while (again) {
        again = false;
        await work();
      }
    } finally {
      busy = false;
    }
  };
}

export function useThreads(
  refresh: () => Promise<void>,
  currentId: string | null,
  /// Called after a read failed: the server may have removed this device.
  failed: () => void,
  /// Reads the list of chats again, without saying that it loads.
  relist: () => Promise<void>,
) {
  const notices = useNotifications();
  const selected = useRef(currentId);
  selected.current = currentId;
  const scheduled = useRef(new Map<string, string>()).current;
  const threads = useRef(new Map<string, Thread>()).current;
  const [, redraw] = useReducer((v: number) => v + 1, 0);
  const running = useRef(new Set<string>()).current;
  const check = useRef(0);
  const waiting = useRef(new Map<string, Waiting>()).current;
  const local = useRef(new Map<string, Chat>()).current;
  const wiped = useRef(false);
  function persist(t: Thread) {
    if (wiped.current) return Promise.resolve();
    const { draft, files, model, thinking, outbox, chat } = t;
    const saved: Saved = {
      chat,
      draft: { draft, files, model, thinking, outbox },
    };
    const keep = draft || files.length || outbox.length;
    if (keep) local.set(chat.id, chat);
    else local.delete(chat.id);
    redraw();
    const write =
      keep || model || thinking ? set(key(chat.id), saved) : del(key(chat.id));
    return write.catch(() => {
      t.savingError = true;
      redraw();
    });
  }
  function change(t: Thread, changes: Partial<Draft>) {
    Object.assign(t, changes);
    void persist(t);
  }
  const scope = useRef("");
  async function restore() {
    const identity = await invoke<string>("history_scope").catch(() => null);
    scope.current = typeof identity === "string" ? identity : "";
    wiped.current = false;
    const cached = await savedChats(scope.current);

    const rows = await entries<string, Saved>().catch(() => []);
    let fresh: Chat | null = null;
    for (const [k, { chat, draft }] of rows) {
      if (!k.startsWith("thread-v1/") || !chat || !draft) continue;
      if (draft.draft || draft.files.length || draft.outbox.length) {
        local.set(chat.id, chat);
        if (chat.updated_at === 0 && !chat.bot_id && !draft.outbox.length)
          fresh = chat;
      }
    }
    redraw();
    return { fresh, cached };
  }
  /// Keeps the list the server sent, and drops the snapshots of chats it no
  /// longer has. The list stops at 200, so it asks about the rest.
  async function listed(chats: Chat[]) {
    const at = scope.current;
    saveChats(at, chats);
    const shown = new Set(chats.map((c) => c.id));
    const missing = (await snapshotIds(at)).filter((id) => !shown.has(id));
    // The server takes at most 1000 ids at once.
    for (let i = 0; i < missing.length; i += 1000) {
      const ids = missing.slice(i, i + 1000);
      const kept = await invoke<string[]>("existing_sessions", {
        request: { ids },
      }).catch(() => null);
      if (!Array.isArray(kept)) return;
      for (const id of ids) if (!kept.includes(id)) writeSnapshot(at, id, null);
    }
  }
  /// Drops every chat and draft kept on this device.
  async function wipe() {
    wiped.current = true;
    scope.current = "";
    for (const t of threads.values()) t.generation++;
    threads.clear();
    local.clear();
    waiting.clear();
    running.clear();
    scheduled.clear();
    const drafts = (await keys<string>().catch(() => [])).filter((k) =>
      k.startsWith("thread-v1/"),
    );
    await Promise.all([clearCache(), delMany(drafts).catch(() => {})]);
  }
  function forget(id: string) {
    dropChat(scope.current, id);
    threads.delete(id);
    local.delete(id);
    waiting.delete(id);
    void del(key(id)).catch(() => {});
  }
  const watching = useRef(false);
  const completed = useRef(new Set<string>()).current;
  /// Runs followed to their end, which the server may list a moment longer.
  const ended = useRef(new Set<string>()).current;
  function notice({ session_id: id, pending, resolved: done }: Pending) {
    const t = threads.get(id);
    if (done) {
      notices.update((list) => resolved(list, id));
      completed.add(pending.query_id);
      if (waiting.get(id)?.query_id === pending.query_id) waiting.delete(id);
      if (t?.question?.text.query_id === pending.query_id) t.question = null;
    } else if (!completed.has(pending.query_id)) {
      waiting.set(id, pending);
      const title = t?.chat.title || "Thingy";
      notices.update((list) =>
        needsInput(list, { id, title, reason: "approval" }, selected.current),
      );
      if (t && !t.question) t.question = { kind: "approval", text: pending };
      if (!t) void refresh();
    }
    redraw();
  }
  async function syncActive() {
    if (document.hidden || !selected.current) return;
    const t = threads.get(selected.current);
    if (!t?.page || t.page.legacy || t.progress || t.loadingOlder) return;
    const generation = ++t.generation;
    const page = await fetchPage(t.chat.id, t.page).catch(() => {
      failed();
      return null;
    });
    if (!page || generation !== t.generation || t.progress) return;
    const previous = t.page.turns;
    if (
      page.more === t.page.more &&
      previous.length === page.turns.length &&
      page.turns.every((turn, i) => turn.history === previous[i].history)
    )
      return;
    accept(t, page);
    void media(t, redraw);
    redraw();
  }
  async function questions() {
    void notices.load();
    if (!watching.current) {
      watching.current = true;
      const channel = new Channel<Pending | null>();
      channel.onmessage = (event) =>
        event ? notice(event) : void notices.load();
      const updates = new Channel<number>();
      let last: number | null = null;
      updates.onmessage = (id) => {
        if (id === last) return;
        last = id;
        void caughtUp();
      };
      void invoke("watch_approvals", { notices: channel, updates }).catch(
        () => {
          watching.current = false;
        },
      );
    }
    await activeRuns();
  }
  /// After another device wrote: its messages, then the reply it runs, as it
  /// streams, then the list of chats.
  const caughtUp = useRef(
    onceAtATime(async () => {
      if (document.hidden) return;
      await syncActive();
      if (!threads.get(selected.current ?? "")?.progress) await activeRuns();
      await relist();
      // A running reply writes often; what comes meanwhile is read together.
      await new Promise((done) => setTimeout(done, 200));
    }),
  ).current;
  async function activeRuns() {
    const id = ++check.current;
    const runs = await invoke<ActiveRun[]>("active_runs", {
      request: {},
    }).catch(() => null);
    if (!runs) failed();
    if (id !== check.current || !runs) return;
    running.clear();
    scheduled.clear();
    for (const run of runs) {
      running.add(run.session_id);
      if (run.scheduled != null)
        scheduled.set(run.session_id, run.scheduled || "Routine");
      const t = threads.get(run.session_id);
      // Whichever device started it, the open chat shows it as it goes.
      if (
        t &&
        selected.current === run.session_id &&
        !t.progress &&
        !t.question &&
        run.status === "running" &&
        !ended.has(run.id)
      )
        void stream(t, null, run.id);
    }
    redraw();
  }
  function applyHistory(t: Thread, history: History) {
    const drawn = Math.max(DRAWN, t.messages.length - t.hidden);
    t.messages = history.messages;
    t.hidden = Math.max(0, t.messages.length - drawn);
    t.scheduled = new Set(history.scheduled);
    const pending = history.pending;
    if (pending && !completed.has(pending.query_id)) {
      t.question = { kind: "approval", text: pending };
      waiting.set(t.chat.id, pending);
    } else if (
      t.question?.kind === "approval" &&
      !t.progress &&
      !t.question.text.query_id.includes("::")
    ) {
      waiting.delete(t.chat.id);
      t.question = null;
    }
  }
  useEffect(() => {
    function visible() {
      if (!document.hidden && threads.size) void questions();
    }
    const timer = setInterval(visible, 20000);
    function resume() {
      visible();
      void syncActive();
    }
    document.addEventListener("visibilitychange", resume);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", resume);
    };
  }, []);
  async function open(chat: Chat, fresh = false) {
    let t = threads.get(chat.id);
    if (!t) {
      const saved = await get<Saved>(key(chat.id)).catch(() => null);
      t = create(chat, saved?.draft ?? empty());
      threads.set(chat.id, t);
    }
    t.chat = chat;
    if (!fresh && !t.progress && chat.updated_at !== 0) {
      if (!t.page && !t.messages.length) {
        const cached = await snapshot(scope.current, chat.id);
        if (cached && !t.progress && !t.messages.length) {
          t.page = cached;
          applyHistory(t, flatten(cached));
        }
      }
      const current = t;
      const generation = ++t.generation;
      async function sync() {
        try {
          const page = await fetchPage(chat.id, current.page);
          if (
            current.generation !== generation ||
            current.progress ||
            threads.get(chat.id) !== current
          )
            return;
          accept(current, page);
          if (!current.outbox.length) current.error = "";
          redraw();
        } catch (error) {
          if (current.generation !== generation) return;
          if (!local.has(chat.id) && !current.messages.length) throw error;
          current.error = "Could not refresh chat. " + String(error);
          redraw();
          return;
        }
        void media(current, redraw);
        const pending = waiting.get(chat.id);
        if (pending) current.question = { kind: "approval", text: pending };
        const snapshot = current.messages;
        void invoke<ActiveRun | null>("active_run", {
          request: { session_id: chat.id },
        })
          .then((run) => {
            if (
              run &&
              run.status === "running" &&
              snapshot === current.messages &&
              !current.progress &&
              !current.question
            ) {
              if (run.scheduled != null)
                scheduled.set(chat.id, run.scheduled || "Routine");
              void stream(current, null, run.id);
            }
          })
          .catch(() => {});
      }
      if (t.messages.length) void sync();
      else await sync();
    }
    if (t.outbox[0]?.attempted && !t.progress && !t.error)
      t.error = "Delivery unconfirmed. Check the conversation before retrying.";
    return t;
  }
  function accept(t: Thread, page: Page) {
    if (threads.get(t.chat.id) !== t) return;
    t.page = page;
    applyHistory(t, flatten(page));
    savePage(scope.current, t.chat, page);
  }
  /// Shows older messages: those held and not drawn yet, else the page before.
  async function older(t: Thread) {
    if (t.hidden) {
      t.hidden = Math.max(0, t.hidden - DRAWN);
      redraw();
      return;
    }
    if (t.progress || t.loadingOlder || !t.page?.more) return;
    t.loadingOlder = true;
    const generation = ++t.generation;
    redraw();
    try {
      const page = await fetchPage(t.chat.id, t.page, true);
      if (t.generation === generation && !t.progress) {
        const held = t.messages.length;
        t.page = page;
        applyHistory(t, flatten(page));
        const added = t.messages.length - held;
        t.hidden = Math.max(0, added - DRAWN);
        t.first -= added;
        savePage(scope.current, t.chat, page);
        void toolDetails(t, redraw);
      }
    } catch (error) {
      t.error = String(error);
    } finally {
      t.loadingOlder = false;
      redraw();
    }
  }
  async function reload(t: Thread) {
    accept(t, await fetchPage(t.chat.id, t.page));
    void media(t, redraw);
  }
  async function stream(
    t: Thread,
    prompt: Prompt | null,
    resume: string | null,
  ) {
    if (t.progress) return;
    t.generation++;
    const { chat } = t;
    const attached =
      prompt ??
      t.outbox.find((p) => p.run === resume && resume !== null) ??
      null;
    if (prompt) {
      prompt.attempted = true;
      void persist(t);
    }
    t.sending = attached?.request_id ?? null;
    const delta = new Channel<ReplyUpdate>();
    const at = Date.now();
    const before = t.messages;
    let turns: Message[] = prompt
      ? [...before, [true, prompt.message, at, []]]
      : before;
    t.messages = turns;
    t.progress = resume ? "Resuming…" : "Sending…";
    // The same steps and line as the desktop's running turn.
    const work: TurnStep[] = [];
    let holdups = noHoldups();
    const alive = () => {
      t.live = liveLine(work, holdups, at);
    };
    alive();
    t.error = "";
    t.failure = "";
    t.runId = resume;
    t.steps = [];
    let reply = "",
      paused = false,
      active = true,
      finished = false,
      proceed = false;
    let steered = false;
    let pending: Promise<void> | null = null;
    // Keep follow-ups in the durable outbox until the running reply takes them.
    const steer = () => {
      const run_id = t.runId;
      if (!run_id || pending || !canSteer(t, false)) return;
      const next = t.outbox.find((p) => p !== attached);
      if (!next || next.attempted) return;
      t.steering = next.request_id;
      next.attempted = true;
      void persist(t);
      pending = (
        next.files.length
          ? invoke<boolean>("steer_run_with", {
              runId: run_id,
              id: next.request_id,
              message: next.message,
              ...uploadsOf(next.files),
            })
          : invoke<boolean>("steer_run", {
              request: { run_id, message: next.message },
            })
      )
        .then((taken) => {
          if (!taken) {
            next.attempted = false;
            t.steer = null;
            return;
          }
          t.outbox = t.outbox.filter((p) => p !== next);
          steered = true;
          turns = [...t.messages, [true, next.message, Date.now(), []]];
          t.messages = turns;
          t.steps = [];
          reply = "";
        })
        .catch(() => {
          t.steer = null;
          t.error =
            "Could not confirm the follow-up. Check the chat before retrying.";
        })
        .finally(() => {
          pending = null;
          t.steering = null;
          void persist(t);
          t.steer?.();
        });
    };
    t.steer = steer;
    if (resume) steer();
    redraw();
    // Until the reply has text, its steps show on their own.
    function drawReply() {
      if (reply) t.messages = [...turns, [false, reply, at, t.steps]];
    }
    delta.onmessage = (u) => {
      if (!active) return;
      const now = Date.now();
      switch (u.kind) {
        case "compacting":
          holdups = heldUp(
            holdups,
            { kind: u.text ? "compacting" : "compacted" },
            now,
          );
          break;
        case "unreachable":
          holdups = heldUp(
            holdups,
            { kind: "connection", reach: u.text ? "lost" : "back" },
            now,
          );
          break;
        default:
          holdups = heldUp(holdups, { kind: "progress" }, now);
      }
      switch (u.kind) {
        case "thinking":
          think(work, u.text, now);
          break;
        case "started":
          t.runId = u.text;
          steer();
          if (prompt) {
            prompt.run = u.text;
            void persist(t);
          }
          break;
        case "tool": {
          const { name, call_id, description } = u.text;
          t.calls = new Map(t.calls).set(call_id, {
            label: description,
            args: t.calls.get(call_id)?.args ?? null,
          });
          t.steps = [
            ...t.steps,
            { name, call_id, output: "", success: false, pending: true },
          ];
          startTool(
            work,
            {
              id: call_id,
              name,
              label: description,
              state: "run",
              agent: null,
              args: null,
              output: null,
            },
            now,
          );
          paused = true;
          drawReply();
          break;
        }
        case "step": {
          const step = u.text;
          endTool(work, step.call_id, step.success, "");
          // A call from before a follow-up ends in the turn that started it.
          const holds = (row: Message) =>
            row[3].some((s) => s.pending && s.call_id === step.call_id);
          if (turns.some(holds)) {
            turns = turns.map((row): Message =>
              holds(row)
                ? [
                    row[0],
                    row[1],
                    row[2],
                    row[3].map((s) => (s.call_id === step.call_id ? step : s)),
                  ]
                : row,
            );
            t.messages = turns;
            drawReply();
            break;
          }
          const started = t.steps.some((s) => s.call_id === step.call_id);
          t.steps = started
            ? t.steps.map((s) => (s.call_id === step.call_id ? step : s))
            : [...t.steps, step];
          drawReply();
          break;
        }
        case "sources":
          t.sources.set(at, u.text);
          break;
        case "text":
          // What it writes after a call is a paragraph of its own.
          if (paused && reply) reply = reply.trimEnd() + "\n\n";
          paused = false;
          reply += u.text;
          if (work.at(-1)?.kind !== "text") write(work, work.length, "", now);
          drawReply();
          break;
        case "failed":
          t.failure = u.text;
          break;
        case "approval":
          if (!completed.has(u.text.query_id)) t.question = u;
          break;
        case "choice":
        case "secret":
          t.question = u;
          break;
      }
      alive();
      if (u.kind === "waiting")
        t.live = { kind: "working", start: at, doing: u.text };
      redraw();
    };
    try {
      const files = prompt?.files ?? [];
      const result = await invoke<
        "completed" | "reconnected" | "waiting" | "cancelled" | "failed"
      >("send", {
        id: chat.id,
        botId: chat.bot_id,
        message: prompt?.message ?? "",
        options: {
          request_id: prompt?.request_id ?? crypto.randomUUID(),
          resume,
          model: prompt?.model ?? null,
          thinking: prompt?.thinking ?? null,
          ...uploadsOf(files),
        },
        delta,
      });
      t.steer = null;
      await pending;
      if (attached) {
        t.outbox = t.outbox.filter((q) => q !== attached);
        void persist(t);
      }
      finished = true;
      if (t.runId && result !== "waiting") ended.add(t.runId);
      proceed = result === "completed" || result === "reconnected";
      if (result !== "waiting") t.question = null;
      if (steered || resume || result === "reconnected" || !proceed || !reply) {
        t.progress = "Loading reply…";
        redraw();
        await reload(t);
        // Stop or a failure can win before the server saves the prompt.
        if (
          (result === "cancelled" || result === "failed") &&
          prompt &&
          !steered &&
          t.messages.length === before.length
        ) {
          t.messages = [
            ...t.messages,
            [true, prompt.message, null, []],
            ...(result === "cancelled"
              ? [[false, "_Stopped_", null, []] satisfies Message]
              : []),
          ];
        }
      } else {
        drawReply();
        if (!files.length) void toolDetails(t, redraw);
        if (files.length) await reload(t);
        else if (t.page?.legacy) {
          const legacy = {
            messages: t.messages,
            scheduled: Array.from(t.scheduled),
            pending: null,
          };
          t.page = { turns: [], legacy, more: false };
          savePage(scope.current, t.chat, t.page);
        } else if (scope.current) {
          const generation = t.generation;
          void fetchPage(t.chat.id, t.page)
            .then((page) => {
              if (generation === t.generation && !page.legacy) {
                accept(t, page);
                redraw();
              } else if (
                generation === t.generation &&
                threads.get(t.chat.id) === t
              )
                savePage(scope.current, t.chat, page);
            })
            .catch(() => {});
        }
      }
      const foreground = document.hidden ? null : selected.current;
      if (t.question) {
        const reason = t.question.kind === "choice" ? "input" : t.question.kind;
        notices.update((list) =>
          needsInput(list, { ...t.chat, reason }, foreground),
        );
      } else if (proceed) {
        notices.update((list) =>
          replyReady(resolved(list, t.chat.id), t.chat, foreground),
        );
      }
      if (result === "waiting") await questions();
    } catch (error) {
      t.steer = null;
      await pending;
      if (!finished && !reply && !steered) t.messages = before;
      t.error = String(error);
    } finally {
      active = false;
      t.progress = null;
      t.live = null;
      t.runId = null;
      t.sending = null;
      redraw();
      if (t.nextRun) {
        const next = t.nextRun;
        t.nextRun = null;
        void stream(t, null, next);
        return;
      }
      void refresh();
      if (
        proceed &&
        !t.error &&
        !t.question &&
        t.outbox[0]?.attempted === false
      )
        void stream(t, t.outbox[0] ?? null, null);
    }
  }
  /// Sends `input` with `kept`, or with the composer's own files.
  function submit(
    t: Thread,
    input: string,
    fromComposer: boolean,
    kept: Attachment[] = [],
  ) {
    const files = fromComposer ? t.files : kept;
    if (!input.trim()) return;
    const prompt: Prompt = {
      attempted: false,
      run: null,
      message: input.trim(),
      files,
      request_id: crypto.randomUUID(),
      model: t.model || null,
      thinking: t.thinking,
    };
    t.outbox.push(prompt);
    if (fromComposer) {
      t.draft = "";
      t.files = [];
    }
    if (!t.chat.updated_at)
      t.chat = {
        ...t.chat,
        title: prompt.message.slice(0, 55) || "Attachment",
        updated_at: Date.now(),
      };
    void persist(t);
    if (t.progress) t.steer?.();
    else if (!t.question && t.outbox.length === 1) void stream(t, prompt, null);
  }
  async function rerun(t: Thread, index: number) {
    if (t.progress || t.question || t.outbox.length) return;
    const stop = stopped(t, index);
    if (!stop?.prompt || !stop.prompt[1].trim()) return;
    const { prompt, start } = stop;
    const id = t.chat.id;
    t.generation++;
    phase(t, "Checking chat");
    t.error = "";
    redraw();
    try {
      const [page, active] = await Promise.all([
        fetchPage(id, t.page),
        invoke<ActiveRun | null>("active_run", { request: { session_id: id } }),
      ]);
      const history = flatten(page);
      const saved = history.messages;
      const expected =
        prompt[2] === null ? t.messages.slice(0, start) : t.messages;
      if (
        active ||
        history.pending ||
        t.outbox.length ||
        saved.length !== expected.length ||
        saved.some(([mine, text, at], i) => {
          const row = expected[i];
          return !row || row[0] !== mine || row[1] !== text || row[2] !== at;
        })
      ) {
        accept(t, page);
        throw Error("Chat changed. Check the latest messages before retrying.");
      }
      if (prompt[2] !== null) {
        await invoke("delete_turns_from", {
          request: { session_id: id, timestamp: prompt[2] },
        });
      }
      t.messages = saved.slice(0, start);
      phase(t, null);
      submit(t, prompt[1], false);
    } catch (e) {
      t.error = String(e);
      phase(t, null);
      redraw();
    }
  }

  /// Sends `text` in place of the prompt at `index`, which goes with every
  /// message after it. Its files are read first, as the server deletes them
  /// with the prompt. Throws with the chat unchanged.
  async function edit(t: Thread, index: number, text: string) {
    if (!canEdit(t, index)) throw Error(EDIT_LOCKED);
    const id = t.chat.id;
    const request = { session_id: id };
    t.generation++;
    phase(t, "Checking chat");
    t.error = "";
    redraw();

    try {
      const [page, active] = await Promise.all([
        fetchPage(id, t.page),
        invoke<ActiveRun | null>("active_run", { request }),
      ]);
      const history = flatten(page);
      const at = savedPrompt(history.messages, t.messages, index);

      if (active || history.pending || t.outbox.length || at === "changed") {
        accept(t, page);
        throw Error("Chat changed. Check the latest messages before editing.");
      }

      const files = at === null ? [] : await sentFiles(id, at);
      if (t.outbox.length) throw Error(EDIT_LOCKED);
      if (at !== null)
        await invoke("delete_turns_from", {
          request: { session_id: id, timestamp: at },
        });
      t.messages = t.messages.slice(0, index);
      phase(t, null);
      submit(t, text, false, files);
    } catch (error) {
      phase(t, null);
      redraw();
      throw error;
    }
  }

  async function retry(t: Thread) {
    const prompt = t.outbox[0];
    if (!prompt || t.progress) return;
    t.generation++;
    phase(t, "Checking delivery");
    redraw();
    try {
      await reload(t);
      const run = await invoke<{ id: string } | null>("active_run", {
        request: { session_id: t.chat.id },
      });
      phase(t, null);
      if (run) {
        await stream(t, null, run.id);
        return;
      }
      await stream(t, prompt, null);
    } catch (e) {
      t.error = String(e);
      phase(t, null);
      redraw();
    }
  }
  function answered(t: Thread, runId: string | null, queryId: string) {
    notices.update((list) => resolved(list, t.chat.id));
    completed.add(queryId);
    if (t.question?.text.query_id === queryId) t.question = null;
    if (waiting.get(t.chat.id)?.query_id === queryId) waiting.delete(t.chat.id);
    redraw();
    if (runId && runId !== t.runId) {
      if (t.progress) t.nextRun = runId;
      else void stream(t, null, runId);
    }
  }
  return {
    notices,
    threads,
    local,
    waiting,
    running,
    scheduled,
    restore,
    listed,
    wipe,
    change,
    questions,
    forget,
    older,
    open,
    submit,
    retry,
    rerun,
    edit,
    answered,
    redraw,
  };
}
