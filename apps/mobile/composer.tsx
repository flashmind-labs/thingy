import { canSteer } from "./threads";
import { useEffect, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Mic,
  Plus,
  Quote,
  Square,
  X,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { ComposerInput } from "../desktop/src/chat/composer-input.tsx";
import {
  type Bot,
  normalizeBotColor,
} from "../desktop/src/lists/bots-state.ts";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { ProviderAuthStatus } from "../desktop/src/settings/models-state.ts";
import { ModelPicker } from "../desktop/src/chat/model-picker.tsx";
import { normalizeThinking } from "../desktop/src/chat/thinking-state.ts";
import { withQuote, quoteBlock } from "../desktop/src/chat/quote-state.ts";
import { attachments } from "./media";
import { Recorder } from "./dictation";
import type { ListedModel as Model } from "../desktop/src/settings/models-state.ts";
import type { Thread, useThreads } from "./threads";

export function Composer({
  auth,
  t,
  threads,
  bot,
  models,
  busy,
  finding,
  closeFind,
}: {
  t: Thread;
  threads: ReturnType<typeof useThreads>;
  bot: Bot | null;
  models: Model[];
  auth: ProviderAuthStatus | null;
  busy: boolean;
  finding: boolean;
  closeFind: () => void;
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
  const [find, search] = useState("");
  const [index, select] = useState(0);
  const [quote, setQuote] = useState("");
  const [error, fail] = useState("");
  const [reading, read] = useState(false);
  const [recording, record] = useState(false);
  const matches = t.messages.flatMap(([mine, text], i) =>
    finding && (find ? text.toLowerCase().includes(find.toLowerCase()) : mine)
      ? [i]
      : [],
  );
  const target = matches[index];
  useEffect(() => {
    if (target === undefined) return;
    const row = document.querySelector(
      `.thread > article[data-index="${target}"]`,
    );
    row?.scrollIntoView({ block: "center" });
    row?.classList.add("found");
    return () => row?.classList.remove("found");
  }, [target, find]);
  useEffect(() => {
    if (finding) return;
    search("");
    select(0);
  }, [finding]);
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
  async function stop() {
    if (!t.runId) return;
    try {
      const id = t.runId;
      t.steer = null;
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
      {finding && (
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
            {matches.length ? index + 1 : 0}/{matches.length}
          </small>
          <button
            aria-label="Previous match"
            disabled={!matches.length}
            onClick={() =>
              select((index + matches.length - 1) % matches.length)
            }
          >
            <ChevronUp size={18} />
          </button>
          <button
            aria-label="Next match"
            disabled={!matches.length}
            onClick={() => select((index + 1) % matches.length)}
          >
            <ChevronDown size={18} />
          </button>
          <button aria-label="Close find" onClick={closeFind}>
            <X size={18} />
          </button>
        </div>
      )}
      {t.files.length > 0 && (
        <div className="actions files">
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
      {quote && (
        <button
          className="quote-pill"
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
      {recording ? (
        <Recorder
          onWords={(words) =>
            threads.change(t, {
              draft: [t.draft, words].filter(Boolean).join(" "),
            })
          }
          onError={fail}
          onClose={() => record(false)}
        />
      ) : (
        <ComposerInput
          botColor={bot ? normalizeBotColor(bot.avatar_color) : null}
          running={!!t.progress}
          textareaRef={field}
          ariaLabel="Message"
          rows={Math.min(5, t.draft.split("\n").length)}
          value={t.draft}
          placeholder={
            t.files.length
              ? "Add a message"
              : bot
                ? "Message " + bot.name
                : "Message Thingy"
          }
          onChange={(draft) => threads.change(t, { draft })}
          onPaste={(e) => {
            const files = Array.from(e.clipboardData.files);
            if (files.length) {
              e.preventDefault();
              void add(files);
            }
          }}
          extra={
            <div className="chat-options">
              <label className="attach">
                <Plus size={22} />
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
                setModelPick={(model) =>
                  threads.change(t, { model: model ?? "" })
                }
                setPick={(thinking) => threads.change(t, { thinking })}
              />
              <button
                type="button"
                className="dictate"
                aria-label="Dictate a message"
                disabled={reading}
                onClick={() => {
                  fail("");
                  record(true);
                }}
              >
                <Mic size={20} />
              </button>
              {t.runId && (
                <button
                  type="button"
                  className="stop"
                  aria-label="Stop reply"
                  onClick={() => void stop()}
                >
                  <Square size={14} fill="currentColor" />
                </button>
              )}
            </div>
          }
          onStop={null}
          onSend={() => threads.submit(t, t.draft, true)}
          sendLabel={
            canSteer(t, !!t.files.length)
              ? "Send into reply"
              : t.progress
                ? "Queue message"
                : "Send"
          }
          sendDisabled={busy || reading || !t.draft.trim()}
        />
      )}
    </>
  );
}
