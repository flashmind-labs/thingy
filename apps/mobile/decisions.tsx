import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { TriangleAlert } from "lucide-react";
import {
  ApprovalActions,
  ApprovalFields,
} from "../desktop/src/chat/approval-items-view.tsx";
import { AllParameters } from "../desktop/src/chat/approval-params-view.tsx";
import {
  onlyOnce,
  type Decision as Scope,
} from "../desktop/src/chat/approvals.ts";
import {
  type EmailRef,
  type EmailView,
  type ReaderState,
  readFailure,
  shownHtml,
  offersImages,
} from "../desktop/src/chat/reader-state.ts";
import type { Question } from "./threads";

export function Decision({
  question: q,
  id,
  answered,
}: {
  question: Question;
  id: string;
  answered: (run: string | null, query: string) => void;
}) {
  const [busy, working] = useState(false),
    [error, fail] = useState(""),
    [selected, pick] = useState<number[]>([]);
  async function answer(call: () => Promise<string | boolean>) {
    if (busy) return;
    working(true);
    fail("");
    try {
      const result = await call();
      if (!result) throw Error("This request is no longer waiting.");
      answered(typeof result === "string" ? result : null, q.text.query_id);
    } catch (e) {
      fail(String(e));
    } finally {
      working(false);
    }
  }
  const queryId = q.text.query_id;
  function card() {
    switch (q.kind) {
      case "approval": {
        const a = q.text.approval;
        const decide = (decision: Scope) =>
          void answer(() => invoke("approve", { id, queryId, decision }));
        return <ApprovalCard request={a} decide={decide} />;
      }
      case "choice": {
        const { ask, run_id: runId } = q.text;
        return (
          <form
            className="ask-card"
            onSubmit={(e) => {
              e.preventDefault();
              const text = String(
                new FormData(e.currentTarget).get("answer") ?? "",
              ).trim();
              if (text || selected.length)
                void answer(() =>
                  invoke("choose_answer", {
                    queryId,
                    runId,
                    options: text ? [] : selected,
                    text: text || null,
                  }),
                );
            }}
          >
            <h3>{ask.question}</h3>
            <div className="ask-options">
              {ask.options.map((o, i) => (
                <label className="choice" key={i}>
                  <input
                    type={ask.multi_select ? "checkbox" : "radio"}
                    checked={selected.includes(i)}
                    onChange={(e) =>
                      pick(
                        !ask.multi_select
                          ? [i]
                          : e.target.checked
                            ? [...selected, i]
                            : selected.filter((n) => n !== i),
                      )
                    }
                  />
                  <span>
                    {o.label}
                    {o.description && <small>{o.description}</small>}
                  </span>
                </label>
              ))}
            </div>
            <input name="answer" placeholder="Or write an answer" />
            <button className="dbtn pri">Submit answer</button>
          </form>
        );
      }
      case "secret": {
        const { ask, run_id: runId } = q.text;
        const server = ask.session.startsWith("server-");
        const submit = (secret: string | null) =>
          void answer(() =>
            invoke("secret_answer", { queryId, runId, secret }),
          );
        return (
          <form
            className="ask-card"
            autoComplete="off"
            onSubmit={(e) => {
              e.preventDefault();
              if (!server) return;
              const field = e.currentTarget.querySelector("input");
              if (field?.value) {
                submit(field.value);
                field.value = "";
              }
            }}
          >
            <div className="ask-title">
              <h3>{ask.prompt}</h3>
              <small>
                {ask.session} {ask.cwd}
              </small>
            </div>
            <pre>{ask.command}</pre>
            {server ? (
              <input
                type="password"
                autoComplete="off"
                required
                aria-label="Secret"
                placeholder="Secret"
              />
            ) : (
              <p>Enter this on your Mac. The value stays on that device.</p>
            )}
            <div className="ask-acts">
              <button
                type="button"
                className="dbtn"
                onClick={() => submit(null)}
              >
                Cancel
              </button>
              {server && <button className="dbtn pri">Send privately</button>}
            </div>
          </form>
        );
      }
    }
  }
  return (
    <fieldset className="decision" disabled={busy}>
      {card()}
      {error && <p role="alert">{error}</p>}
    </fieldset>
  );
}

function ApprovalCard({
  request,
  decide,
}: {
  request: Extract<Question, { kind: "approval" }>["text"]["approval"];
  decide: (decision: Scope) => void;
}) {
  const [reader, show] = useState<ReaderState | null>(null);
  async function read(email: EmailRef) {
    show({ kind: "loading" });
    try {
      const item = await invoke<EmailView>("read_email", { email });
      show({ kind: "ready", email: item, images: false });
    } catch (e) {
      show({ kind: "failed", message: readFailure(e) });
    }
  }
  if (reader) {
    return (
      <section>
        <button className="dbtn" onClick={() => show(null)}>
          Back to approval
        </button>
        {reader.kind === "loading" ? (
          <p role="status">Reading email…</p>
        ) : reader.kind === "failed" ? (
          <p role="alert">{reader.message}</p>
        ) : (
          <>
            <h3>{reader.email.subject}</h3>
            <p>{reader.email.from}</p>
            {offersImages(reader) && (
              <button
                className="dbtn"
                onClick={() => show({ ...reader, images: true })}
              >
                Show images
              </button>
            )}
            {reader.email.body.kind === "text" ? (
              <p>{reader.email.body.text}</p>
            ) : (
              <iframe
                sandbox=""
                title="Email"
                referrerPolicy="no-referrer"
                srcDoc={shownHtml(reader.email.body, reader.images) ?? ""}
              />
            )}
            {reader.email.attachments.map((file, i) => (
              <p key={i}>{file.name}</p>
            ))}
          </>
        )}
      </section>
    );
  }
  // The server's caution is a note over the card's facts, not one of them.
  const caution = request.fields.find((f) => f.label === "Warning");
  const facts = request.fields.filter((f) => f !== caution);
  return (
    <div className="dcard ask-card">
      <div className="head">
        <span className="ask-app" aria-hidden="true">
          {Array.from(request.app)[0]?.toUpperCase()}
        </span>
        <div className="dcol">
          <b>{request.action}?</b>
          <small>{request.app} asks first</small>
        </div>
      </div>
      {caution && (
        <p className="ask-note">
          <TriangleAlert size={16} aria-label="Warning" />
          {caution.value}
        </p>
      )}
      <ApprovalFields fields={facts} openReader={read} />
      <AllParameters json={request.arguments} />
      <ApprovalActions
        once={onlyOnce(request.action)}
        answer={decide}
        shortcuts={false}
      />
    </div>
  );
}
