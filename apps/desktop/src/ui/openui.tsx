// OpenUI blocks in the assistant's replies, drawn by the official OpenUI Lang
// runtime with Thingy's own components (openui-library.tsx).
// A reply's markup is written as HTML, so each fenced `openui` block in it is
// found after the write and drawn by React in a host placed before the block,
// with the skin's tokens and no iframe.
import { memo, Suspense, use, useCallback, useState, type ReactNode } from "react";
import { createDocumentScope } from "./document-root.tsx";
import { CopyButton, Spinner } from "./kit.tsx";
import { AskToLoad, useAskedCalls, type Asks, type ToolRequest } from "./openui-asks.tsx";
import { invoke } from "./tauri.ts";

/// Sends a button's message or a form's values as the user's next message.
export type OpenUiActionHandler = (text: string) => void;

// ---------- Blocks in a reply ----------

/// The blocks drawn in one reply: their hosts, in the order of the blocks.
interface Drawn { id: number; hosts: HTMLElement[] }
const drawn = new WeakMap<HTMLElement, Drawn>();
const scope = createDocumentScope<string>();
let replies = 0;

/// What the next flush gives React: blocks to draw and slots to drop.
let pending: { slot: string; host: HTMLElement; content: ReactNode }[] = [], dropped: string[] = [], queued = false;

/// The flush runs after the caller returns, since a reply is written while React commits.
function flushSoon() {
  if (queued) return;
  queued = true;
  queueMicrotask(() => {
    queued = false;
    const draw = pending, drop = dropped;
    pending = [];
    dropped = [];
    if (drop.length) scope.remove(drop);
    if (draw.length) scope.set(draw);
  });
}

const OPENUI_BLOCKS = "pre > code.language-openui, pre > code.language-openui-streaming";

/// Draws the OpenUI blocks in `reply`, whose markup was just written. A block
/// keeps its host from one write to the next, so a reply that streams on does
/// not reset a form the reader is filling in. With `held`, pictures and data load only when pressed.
export function drawOpenUi(reply: HTMLElement, onAction: OpenUiActionHandler, held: boolean) {
  const codes = reply.querySelectorAll<HTMLElement>(OPENUI_BLOCKS);
  let state = drawn.get(reply) ?? null;
  if (!codes.length && !state) return;

  if (!state) {
    state = { id: ++replies, hosts: [] };
    drawn.set(reply, state);
  }

  const { id, hosts } = state;

  codes.forEach((code, index) => {
    const pre = code.parentElement;
    if (!pre) return;
    const host = hosts[index] ?? document.createElement("div");
    hosts[index] = host;
    host.className = "oui-host";
    // The source stays in the page, out of sight, under what it draws.
    pre.hidden = true;
    pre.before(host);
    const streaming = code.classList.contains("language-openui-streaming");
    pending.push({ slot: `${id}:${index}`, host, content: <OpenUiBlock source={code.textContent ?? ""} streaming={streaming} held={held} onAction={onAction} /> });
  });

  for (let index = hosts.length - 1; index >= codes.length; index--) {
    hosts.pop();
    dropped.push(`${id}:${index}`);
  }

  flushSoon();
}

/// Forgets the blocks of a reply that left the page.
export function dropOpenUi(reply: HTMLElement) {
  const state = drawn.get(reply);
  if (!state) return;
  drawn.delete(reply);
  const gone = new Set(state.hosts.map((_, index) => `${state.id}:${index}`));
  pending = pending.filter(entry => !gone.has(entry.slot));
  dropped.push(...gone);
  flushSoon();
}

// ---------- The runtime ----------

type Runtime = typeof import("./openui-library.tsx");
let runtime: Promise<Runtime | null> | null = null;

/// The OpenUI runtime and Thingy's library load in their own chunk when the
/// first block is drawn, so a chat without blocks does not pay for them.
/// Null when the chunk did not load: the blocks then show as code.
function loadRuntime(): Promise<Runtime | null> {
  // The runtime's development build would otherwise fetch its inspector from a CDN and mount it in the page.
  Reflect.set(globalThis, Symbol.for("openui.devtools.autoMount"), true);
  runtime ??= import("./openui-library.tsx").catch((error: unknown) => {
    console.warn("loading the OpenUI runtime:", error);
    return null;
  });

  return runtime;
}

// ---------- One block ----------

interface BlockProps { source: string; streaming: boolean; held: boolean; onAction: OpenUiActionHandler }

const SourceAsCode = ({ source }: { source: string }) => <pre className="dcode"><code className="language-openui-source">{source}</code></pre>;
const Loading = () => <div className="oui-loading"><Spinner dot /> Drawing</div>;

export const OpenUiBlock = memo(function OpenUiBlock(props: BlockProps) {
  return <Suspense fallback={<Loading />}><LoadedBlock {...props} /></Suspense>;
});

/// What the runtime made of the source it was last given.
type Parsed = "unknown" | "drawn" | "empty";

/// Runs live OpenUI `Query(...)` calls through the server's strictly read-only endpoint.
async function runQuery(request: ToolRequest) {
  const raw = await invoke<string | null>("query_dashboard_tool", {
    tool: request.name,
    arguments: JSON.stringify(request.arguments ?? {}),
  });
  if (typeof raw !== "string") return { content: [] };
  return { content: [{ type: "text", text: raw }] };
}

/// The questions of a held card, with what its queries ask for now. Only the renderer knows that.
function CardAsks({ asks, useDataSources }: { asks: Asks; useDataSources: Runtime["useDataSources"] }) {
  const queries = useDataSources()?.queries ?? {};
  return <AskToLoad asks={asks} current={Object.values(queries).flatMap(({ toolName, args }) => toolName === undefined ? [] : [{ tool: toolName, args: typeof args === "object" && args !== null ? Object.fromEntries(Object.entries(args)) : {} }])} />;
}

function LoadedBlock({ source, streaming, held, onAction }: BlockProps) {
  const loaded = use(loadRuntime());
  const [parsed, setParsed] = useState<Parsed>("unknown");
  const [problems, setProblems] = useState<readonly string[]>([]);
  const [showSource, setShowSource] = useState(false);

  const act = useCallback((event: { type: string; params: Record<string, unknown>; humanFriendlyMessage: string }) => {
    if (event.type === "open_url") {
      // The desktop opens web links in the browser, and nothing else.
      if (typeof event.params.url === "string") invoke("open_url", { url: event.params.url }).catch(() => {});
      return;
    }

    if (event.type !== "continue_conversation" || !event.humanFriendlyMessage) return;
    // What a button passes along with its message goes with it, since the assistant sees only the message.
    const context = event.params.context;
    onAction(context === undefined ? event.humanFriendlyMessage : `${event.humanFriendlyMessage}\n\nContext: ${typeof context === "string" ? context : JSON.stringify(context)}`);
  }, [onAction]);

  const { callTool, asks } = useAskedCalls(source, held, runQuery);

  if (!loaded) return <SourceAsCode source={source} />;
  const { Renderer, thingyLibrary, HoldPictures, useDataSources } = loaded;
  const empty = parsed === "empty";

  return (
    <HoldPictures.Provider value={held}><Renderer.Root
      response={source}
      library={thingyLibrary}
      isStreaming={streaming}
      toolProvider={{ callTool }}
      onAction={act}
      onParseResult={result => setParsed(result?.root || result?.rootExpression ? "drawn" : "empty")}
      onError={errors => setProblems(errors.map(error => error.message))}
      publishObservability={false}
    >
      {empty && !streaming ? (
        // A finished block with nothing to draw shows as the code it is.
        <SourceAsCode source={source} />
      ) : (
        <div className="oui-block" data-openui={streaming ? "streaming" : "ready"}>
          <div className="oui-tools" data-active={showSource ? "true" : undefined}>
            <button type="button" className="dcopy" onClick={() => setShowSource(open => !open)}>{showSource ? "View UI" : "Source"}</button>
            <CopyButton text={source} className="dcopy" />
          </div>

          {showSource && (
            <pre className="oui-source">
              <code>{source}</code>
              {problems.map((problem, index) => <span className="oui-problem" key={index}>{problem}</span>)}
            </pre>
          )}
          {held && <CardAsks asks={asks} useDataSources={useDataSources} />}
          {/* The drawn block stays mounted under its source, so what was typed in it is kept. */}
          <Renderer.Content className="oui-body" hidden={showSource} />
          {empty && <Loading />}
        </div>
      )}
    </Renderer.Root></HoldPictures.Provider>
  );
}
