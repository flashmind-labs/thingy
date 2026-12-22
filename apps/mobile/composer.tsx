import { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  Paperclip,
  Search,
  Square,
  Telescope,
  Quote,
  Mic,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { AvatarFace } from "../desktop/src/ui/avatar.tsx";
import {
  type Bot,
  normalizeBotColor,
} from "../desktop/src/lists/bots-state.ts";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { ProviderAuthStatus } from "../desktop/src/settings/models-state.ts";
import { ModelPicker } from "../desktop/src/chat/model-picker.tsx";
import { normalizeThinking } from "../desktop/src/chat/thinking-state.ts";
import { withQuote, quoteBlock } from "../desktop/src/chat/quote-state.ts";
import { attachments, transcribe } from "./media";
import type { Model } from "./settings";
import type { Thread, useThreads } from "./threads";

export function Composer({
  auth,
  t,
  threads,
  bot,
  models,
  busy,
}: {
  t: Thread;
  threads: ReturnType<typeof useThreads>;
  bot: Bot | null;
  models: Model[];
  auth: ProviderAuthStatus | null;
  busy: boolean;
}) {
  type Defaults = {
    model: string;
    thinking: string | null;
    default_thinking: string | null;
  };

  const [defaults, setDefaults] = useState<Defaults | null>(null);
  useEffect(() => {
    let active = true;
    void invoke<{ chat: Defaults; jobs: { job: string; setting: Defaults }[] }>(
      "owner_models",
      { request: {} },
    )
      .then((owner) => {
        if (active && owner?.chat)
          setDefaults(
            owner.jobs.find((job) => job.job === "chat")?.setting ?? owner.chat,
          );
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [auth?.chatgpt_connected, auth?.openrouter_connected]);
  const field = useRef<HTMLTextAreaElement>(null);
  const [find, search] = useState<string | null>(null);
  const [index, select] = useState(0);
  const [quote, setQuote] = useState("");
  const [error, fail] = useState("");
  const [reading, read] = useState(false);
  const matches = t.messages.flatMap(([mine, text], i) =>
    (
      find
        ? text.toLowerCase().includes(find.toLowerCase())
        : find === "" && mine
    )
      ? [i]
      : [],
  );
  const target = matches[index];
  useEffect(() => {
    if (target === undefined) return;
    const row = document.querySelectorAll(".thread > article")[target];
    row?.scrollIntoView({ block: "center" });
    row?.classList.add("found");
    return () => row?.classList.remove("found");
  }, [target, find]);
  useEffect(() => {
    function selection() {
      const s = document.getSelection();
      setQuote(
        s?.anchorNode?.parentElement?.closest(".thread article") &&
          s.focusNode?.parentElement?.closest(".thread article")
          ? s.toString()
          : "",
      );
    }
    document.addEventListener("selectionchange", selection);
    return () => document.removeEventListener("selectionchange", selection);
  }, []);
  async function add(files: File[]) {
    fail("");
    read(true);
    try {
      threads.change(t, { files: await attachments(files, t.files) });
    } catch (e) {
      fail(String(e));
    } finally {
      read(false);
    }
  }
  async function dictate(file: File) {
    read(true);
    fail("");
    try {
      const words = await transcribe(file);
      threads.change(t, { draft: [t.draft, words].filter(Boolean).join(" ") });
    } catch (e) {
      fail(String(e));
    } finally {
      read(false);
    }
  }
  async function stop() {
    if (!t.runId) return;
    try {
      const id = t.runId;
      await invoke("stop", { request: { id } });
      if (t.runId !== id || !t.progress) return;
      t.progress = "Stopping…";
      threads.redraw();
    } catch (e) {
      fail(String(e));
    }
  }
  return (
    <>
      {reading && <small role="status">Processing attachment…</small>}
      {error && (
        <button className="derr" onClick={() => fail("")}>
          {error} ×
        </button>
      )}
      {find !== null && (
        <div className="actions finder">
          <input
            autoFocus
            type="search"
            aria-label="Find in chat"
            placeholder="Find in chat"
            value={find}
            onChange={(e) => {
              search(e.target.value);
              select(0);
            }}
          />
          <small>
            {!find && "Prompts "}
            {matches.length ? index + 1 : 0}/{matches.length}
          </small>
          <button
            disabled={!matches.length}
            onClick={() =>
              select((index + matches.length - 1) % matches.length)
            }
          >
            Previous
          </button>
          <button
            disabled={!matches.length}
            onClick={() => select((index + 1) % matches.length)}
          >
            Next
          </button>
          <button onClick={() => search(null)}>Close</button>
        </div>
      )}
      {t.files.length > 0 && (
        <div className="actions">
          {t.files.map((file, i) => (
            <button
              key={i}
              disabled={reading}
              onClick={() =>
                threads.change(t, { files: t.files.filter((_, n) => n !== i) })
              }
            >
              {file.mime.startsWith("image/") && (
                <img src={file.data} alt="" width="32" />
              )}
              {file.name} ×
            </button>
          ))}
        </div>
      )}
      <div className="chat-options">
        {quote && (
          <button
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => {
              const block = quoteBlock(quote);
              if (block)
                threads.change(t, { draft: withQuote(t.draft, block).value });
              setQuote("");
              field.current?.focus();
            }}
          >
            <Quote size={15} />
            Quote
          </button>
        )}
        <label className="attach">
          <Paperclip size={17} />
          <input
            aria-label="Attach files"
            type="file"
            multiple
            disabled={reading}
            onChange={(e) => {
              void add(Array.from(e.target.files ?? []));
              e.target.value = "";
            }}
          />
        </label>
        <ModelPicker
          providerAuth={auth}
          openUsage={(url) => {
            if (url.startsWith("https://")) void openUrl(url);
          }}
          all={models}
          defaultId={bot?.model || defaults?.model || "Default model"}
          modelOverride={t.model || null}
          thinkingOverride={t.thinking}
          settingsThinking={normalizeThinking(
            defaults?.thinking ?? defaults?.default_thinking ?? null,
          )}
          setModelPick={(model) => threads.change(t, { model: model ?? "" })}
          setPick={(thinking) => threads.change(t, { thinking })}
        />
        <button
          aria-pressed={t.research}
          aria-label="Research"
          onClick={() => threads.change(t, { research: !t.research })}
        >
          <Telescope size={16} />
          <span>Research</span>
        </button>
        <label className="attach">
          <Mic size={17} />
          <input
            aria-label="Dictate a message"
            type="file"
            accept="audio/*"
            capture="user"
            disabled={reading}
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void dictate(file);
              e.target.value = "";
            }}
          />
        </label>
        <button
          aria-label="Find messages"
          onClick={() => search(find === null ? "" : null)}
        >
          <Search size={16} />
        </button>
      </div>
      <form
        className="dinput"
        onSubmit={(e) => {
          e.preventDefault();
          if (!busy && !reading) threads.submit(t, t.draft, true);
        }}
      >
        <AvatarFace
          color={bot ? normalizeBotColor(bot.avatar_color) : null}
          mood={t.progress ? "thinking" : "idle"}
        />
        <textarea
          ref={field}
          aria-label="Message"
          rows={Math.min(5, t.draft.split("\n").length)}
          value={t.draft}
          placeholder={
            t.files.length
              ? "Add a message"
              : bot
                ? "Message " + bot.name
                : "Message Thingy"
          }
          onChange={(e) => threads.change(t, { draft: e.target.value })}
          onPaste={(e) => {
            const files = Array.from(e.clipboardData.files);
            if (files.length) {
              e.preventDefault();
              void add(files);
            }
          }}
        />
        {t.runId && (
          <button
            className="dbtn"
            type="button"
            aria-label="Stop reply"
            onClick={() => void stop()}
          >
            <Square size={16} />
          </button>
        )}
        <button
          type="submit"
          className="dsend"
          aria-label={t.progress ? "Queue message" : "Send"}
          disabled={busy || reading || !t.draft.trim()}
        >
          <ArrowUp size={21} />
        </button>
      </form>
    </>
  );
}
