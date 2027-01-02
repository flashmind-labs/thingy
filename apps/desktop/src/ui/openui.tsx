// OpenUI blocks in the assistant's replies, drawn by the official OpenUI Lang
// runtime with Thingy's own components (openui-library.tsx).
// A reply's markup is written as HTML, so each fenced `openui` block in it is
// found after the write and drawn by React in a host placed before the block,
// with the skin's tokens and no iframe.
import { memo, Suspense, use, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createDocumentScope } from "./document-root.tsx";
import { CopyAction, IconAction, Spinner } from "./kit.tsx";
import { CardPicturesContext, HoldPictures } from "../share/held-picture-view.tsx";
import { AskForPictures, AskToAct, AskToLoad, asksFirst, shownPage, useAskedCalls, usePictureAsks, withOffer, type Asks, type KeptYes, type Offer, type ToolRequest } from "./openui-asks.tsx";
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
/// not reset a form the reader is filling in. With `held`, all that a card does
/// waits for a press.
export function drawOpenUi(reply: HTMLElement, onAction: OpenUiActionHandler, held: boolean) {
  const codes = [...reply.querySelectorAll<HTMLElement>(OPENUI_BLOCKS)].filter(
    code => !code.closest(".oui-host, .dcode-host"),
  );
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
    // One in its place stays there: a move would take the focus from a field in it.
    if (host.nextSibling !== pre && !host.contains(pre)) pre.before(host);
    const streaming = code.classList.contains("language-openui-streaming");
    pending.push({ slot: `${id}:${index}`, host, content: <OpenUiBlock source={code.textContent ?? ""} streaming={streaming} held={held} kept={null} onAction={onAction} /> });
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

/// `held`: all that the card does asks first. `kept`: where a dashboard keeps its yeses, else null.
interface BlockProps { source: string; streaming: boolean; held: boolean; kept: KeptYes | null; onAction: OpenUiActionHandler }

const SourceAsCode = ({ source }: { source: string }) => <pre className="dcode"><code className="language-openui-source">{source}</code></pre>;
const Loading = () => <div className="oui-loading"><Spinner dot /> Drawing</div>;

export const OpenUiBlock = memo(function OpenUiBlock(props: BlockProps) {
  // Held or free from now on, it starts anew: a query that waits for a press would wait for good.
  return <Suspense fallback={<Loading />}><LoadedBlock key={props.held ? "held" : "free"} {...props} /></Suspense>;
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

/// The questions of a card, with what its queries ask for now. Only the renderer knows that.
function CardAsks({ asks, kept, useDataSources }: { asks: Asks; kept: boolean; useDataSources: Runtime["useDataSources"] }) {
  const queries = useDataSources()?.queries ?? {};
  return <AskToLoad asks={asks} kept={kept} current={Object.values(queries).flatMap(({ toolName, args }) => toolName === undefined ? [] : [{ tool: toolName, args: typeof args === "object" && args !== null ? Object.fromEntries(Object.entries(args)) : {} }])} />;
}

function LoadedBlock({ source, streaming, held, kept, onAction }: BlockProps) {
  const loaded = use(loadRuntime());
  // What stands in the card's own text, and so does not ask, but where all does.
  const rest = useMemo(() => held || !loaded ? null : loaded.atRest(source, loaded.thingyLibrary, loaded.writtenPick), [held, loaded, source]);
  const [parsed, setParsed] = useState<Parsed>("unknown");
  const [problems, setProblems] = useState<readonly string[]>([]);
  const [showSource, setShowSource] = useState(false);

  const act = useCallback((event: { type: string; params: Record<string, unknown>; humanFriendlyMessage: string }) => {
    if (event.type === "open_url") {
      const address = event.params.url;
      if (typeof address !== "string") return;
      // The desktop opens web links in the browser, and nothing else.
      if (rest?.fixedPage(address)) invoke("open_url", { url: address }).catch(() => {});
      else setOffers(waiting => withOffer(waiting, { kind: "open", address }));
      return;
    }

    if (event.type !== "continue_conversation" || !event.humanFriendlyMessage) return;
    // What a button passes along with its message goes with it, since the assistant sees only the message.
    const context = event.params.context;
    const message = context === undefined ? event.humanFriendlyMessage : `${event.humanFriendlyMessage}\n\nContext: ${typeof context === "string" ? context : JSON.stringify(context)}`;
    // It goes to the user's own assistant and shows in the chat, so elsewhere one press is enough.
    if (!held) onAction(message);
    else setOffers(waiting => withOffer(waiting, { kind: "send", message, done: () => {} }));
  }, [held, rest, onAction]);

  // A finished card that changed is another card: it starts anew, with no yes, question or data of the last.
  const [version, setVersion] = useState({ count: 0, source: streaming ? null : source });
  if (!streaming && version.source !== source) setVersion({ count: version.count + (version.source === null ? 0 : 1), source });
  const { callTool, asks } = useAskedCalls(version.count, request => !rest || asksFirst(request, rest), runQuery, kept);
  const { pictures, asks: pictureAsks } = usePictureAsks(version.count, source, rest, streaming, kept);

  const [offers, setOffers] = useState<readonly Offer[]>([]);
  useEffect(() => { setOffers([]); }, [version.count]);
  const accept = (offer: Offer) => {
    setOffers(waiting => waiting.filter(each => each !== offer));
    if (offer.kind === "send") { offer.done(); return onAction(offer.message); }
    const url = shownPage(offer.address);
    if (url) invoke("open_url", { url }).catch(() => {});
  };
  // Once a question was here, the focus can come back to the card.
  const asked = useRef(held);
  asked.current ||= offers.length > 0 || asks.list.length > 0 || pictureAsks.list.length > 0;
  const offerMessage = useCallback((message: string, done: () => void) => { setOffers(waiting => withOffer(waiting, { kind: "send", message, done })); }, []);

  if (!loaded) return <SourceAsCode source={source} />;
  const { Renderer, thingyLibrary, SendContext, useDataSources } = loaded;
  const empty = parsed === "empty";

  return (
    <HoldPictures.Provider value={held}><CardPicturesContext.Provider value={held ? null : pictures}><SendContext.Provider value={held ? offerMessage : null}><Renderer.Root
      key={version.count}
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
        <div className="oui-block" tabIndex={asked.current ? -1 : undefined} data-openui={streaming ? "streaming" : "ready"}>
          <div className="oui-tools" data-active={showSource ? "true" : undefined}>
            <IconAction icon={showSource ? "eye" : "code"} label={showSource ? "View UI" : "Source"} disabled={false} run={() => setShowSource(open => !open)} />
            <CopyAction label="Copy" text={source} />
          </div>

          {showSource && (
            <pre className="oui-source">
              <code>{source}</code>
              {problems.map((problem, index) => <span className="oui-problem" key={index}>{problem}</span>)}
            </pre>
          )}
          {!streaming && <AskToAct offers={offers} act={accept} cancel={() => setOffers([])} />}
          {!streaming && <CardAsks asks={asks} kept={kept !== null} useDataSources={useDataSources} />}
          {!streaming && <AskForPictures asks={pictureAsks} kept={kept !== null} />}
          {/* The drawn block stays mounted under its source, so what was typed in it is kept. */}
          <Renderer.Content className="oui-body" hidden={showSource} />
          {empty && <Loading />}
        </div>
      )}
    </Renderer.Root></SendContext.Provider></CardPicturesContext.Provider></HoldPictures.Provider>
  );
}
