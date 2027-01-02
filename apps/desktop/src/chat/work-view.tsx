import { AppLogo } from "./applogo-view.tsx";
import { BackgroundView } from "./background-view.tsx";
import { openReader } from "./reader.ts";
import { ApprovalActions, ApprovalFields } from "./approval-items-view.tsx";
import { showsAll } from "./approvals.ts";
import { shownWhole, WholeFields } from "./whole-fields.tsx";
import { AllParameters } from "./approval-params-view.tsx";

import { createContext, Fragment, memo, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { useStore, type StoreApi } from "zustand";
import { COPY_ICON, ICON, Icon } from "../ui/icons.tsx";
import { AvatarFace } from "../ui/avatar.tsx";
import { invoke } from "../ui/tauri.ts";
import { openSaveReply, replyMarkdown } from "./reply-export.ts";
import { messageLinks } from "./turnrows.ts";
import { openMenu } from "../ui/menu.ts";
import { MOBILE } from "../ui/platform.ts";
import { writeClipboard } from "../ui/parts.ts";
import { liveText } from "./karaoke.ts";
import { clock, thoughtLabel } from "./turn-format.ts";
import { attachLive } from "./thoughtlive.ts";
import { AgentTurnHeading, LiveLineView, tickClocks, type TurnHeading } from "./turn-heading-view.tsx";
import { RouteView } from "./route-view.tsx";
import { ShownView } from "./shown-view.tsx";
import { legDetail, pinDetail, tripPath, type MapCard, type TripCard, type TripMode, type TripStop } from "./shown-state.ts";
import { OpenUiMap, type MapLine } from "../ui/openui-map.tsx";
import { MemoryTags, Sources, type Source } from "./sources-view.tsx";
import { AgentsCard, useArrival, WorkStepRow, WorkStepsRow } from "./step-rows.tsx";
import { ChartView } from "./chart-view.tsx";
import { AudioPlayer, PendingVideo, VideoPlayer } from "./player.tsx";
import { panelKind, openPanel } from "./panel.ts";
import { isInteractivePage, pageTitle, playableAs } from "./panel-state.ts";
import { copyPic, copyUrl, fileKind, fileSize, GONE, GONE_PIC, isPicGone, loadPicThumb, openFile, openViewer, picMime, pictures, pictureThumbs, savePic, savePicturesZip, saveSentFile, saveUrl, type PicRef, type ProductCard, type SentFile, type SentImage, type ViewerPic } from "./media.ts";
import { canRetryIteration, findIterationByKey, formatImageUsage, parseDisplayedImageEdit, parseGeneratedMeta, studioFlights, userPictureKey, type DisplayedEditItem } from "./image-edits-state.ts";
import { useIterationPrefs, visibleGroupIterations } from "./image-lineage.ts";
import { cleanMediaDirectiveHtml } from "./model-state.ts";
import { CompareSplitIcon, isTransientGuidePicture, latestAlbumViewerPics, openAlbumPicture, openChatPicture, openChatPictureForRetry, openChatPictureInSidePanel, openPictureInSidePanel, openPictureWithIterations, sentImagesToViewerPics, useIterationAnalysis, useIterationGroups } from "./image-edit-view.tsx";
import { turnState } from "./turn-state.ts";
import { VOICE_ICON } from "../bar/live.ts";
import { windowHooks } from "../bar/core.ts";
import { mentionSpansIn, type Mention } from "./mentions-state.ts";
import { openSession } from "./history.ts";
import { drawCodeBlocks, dropCodeBlocks } from "./code-view.tsx";
import { drawOpenUi, dropOpenUi } from "../ui/openui.tsx";
import { paneShown } from "../ui/active.ts";
import { isHeldFile, noteFile } from "../share/held-files.ts";
import { HoldPictures, useHeldPicture } from "../share/held-picture-view.tsx";
import { shownAddress, webUrl } from "../share/held-picture.ts";
import { drawnHtml, holdsPictures, type TextOrigin } from "../share/other-text.ts";
import { fadeIn, reducedMotion } from "../ui/dom.ts";
import { patchHtml, textLength } from "../ui/patch-html.ts";
import { chatAsk } from "./chat-shell.tsx";
import { ItemPicker, useReplyItems } from "./reply-items.tsx";
import { SectionList, useReplySections } from "./reply-sections.tsx";
import { setAsk } from "./queue.ts";
import { endTextFade, fadeNewText } from "../ui/text-fade.ts";
import type { ChatBody } from "../ui/turn.ts";
import { typeOn } from "./typing-state.ts";
import { send } from "./runs.ts";
import { PromptEditor } from "./prompt-editor.tsx";
import type { AskFile } from "./attach.ts";
import { destination, phaseNotice } from "./secret-cards-state.ts";
import { answeredChoice, answerLine, typed, type AnsweredChoice } from "./choice-cards-state.ts";
import { approvalDock, placeTurnElement, setView, type ApprovalView, type ChoiceView, type SecretView, type WorkLive, type WorkBlock, type WorkRow, type ReplyActions, type Sent, type SentItem, type StoppedView, type TranscriptState, type Turn, type TurnView, type WorkThought, type WorkView } from "./transcript.ts";
import { SyncChatTail } from "../center/sync-status.tsx";
import type { VideoInfo } from "./video-state.ts";


// A chat's transcript as React draws it: one list of turns, each drawn from
// its view in the transcript store, then the background work waiting on the
// chat. A turn draws again only when its view changes.

export function TranscriptView({ store, body }: { store: StoreApi<TranscriptState>; body: ChatBody }) {
  const { turns, background, shared, session } = useStore(store);
  const dock = useStore(approvalDock, ({ at }) => at?.body === body ? at.host : null);
  // The prompt has little room, so a long card scrolls there. One that has to show all of its text stays in the chat.
  const waiting = dock ? turns.findLast(view => view.approval && !showsAll(view.approval.action)) ?? null : null;
  // A prompt cannot be edited while the chat answers or waits on a card.
  const locked = turns.some(view => view.work?.running || view.approval);
  // A webhook's post is no part of a shared chat.
  const lastCopied = turns.findLastIndex(view => view.copied && !view.posted);
  return <Session value={session}>{turns.map((view, index) => <Fragment key={view.turn.key}><TurnRow view={view} turnIndex={index} locked={locked} docked={view === waiting} shared={shared} />{index === lastCopied && <div className="dshared-end" role="separator" aria-label={SHARED_END}>{SHARED_END}</div>}</Fragment>)}{dock && <DockedApproval value={waiting?.approval ?? null} host={dock} />}{background && <div className="dworkq dgrid8"><BackgroundView value={background} /></div>}<SyncChatTail session={session} hasTurns={turns.length > 0} locked={locked} /></Session>;
}

/// The ID of the chat a part is drawn in.
const Session = createContext<string | null>(null);

/// Whether `file`, which a tool sent, is held, and keeps that for where it opens later.
function useHeldFile(file: { id: string } | null): boolean {
  const inHeldTurn = useContext(HoldPictures), session = useContext(Session), id = file?.id ?? null;
  // Before a press can come.
  useLayoutEffect(() => { if (id !== null) noteFile(id, session, inHeldTurn); }, [id, session, inHeldTurn]);
  return inHeldTurn || (id !== null && isHeldFile(id));
}

const SHARED_END = "The shared chat ends here. Your own messages start below.";

function linkMenu(event: React.MouseEvent) {
  if (MOBILE || !(event.target instanceof Element)) return;

  const link = event.target.closest(".said a[href], .dreplytext a[href]");
  if (!(link instanceof HTMLAnchorElement) || !webUrl(link.href)) return;

  const address = link.href;
  openMenu(event.nativeEvent, link.host, [
    { label: "Copy link address", on: () => void writeClipboard(address).catch(error => console.warn(error)) },
  ]);
}

const TurnRow = memo(function TurnRow({ view, turnIndex, locked, docked, shared }: { view: TurnView; turnIndex: number; locked: boolean; docked: boolean; shared: boolean }) {
  const { turn, copied, posted } = view;
  const origin: TextOrigin = copied ? "shared" : shared ? "beside_shared" : "own", replyOrigin = origin === "own" && view.readShared ? "beside_shared" : origin;
  // What comes after the turn was seen running arrives; a turn read back is there at once.
  const live = useRef(false);
  live.current ||= !!view.work?.running;
  const actions = view.actions && <Arriving live={live.current} className="dreplyacts"><ReplyActionsView value={view.actions} /></Arriving>;
  const promptText = turnState(turn).question ?? "";

  return <div className={`turn dcoderlog${copied ? " copied" : ""}${posted ? " posted" : ""}`} data-at={view.at ?? undefined} onContextMenu={linkMenu} ref={element => placeTurnElement(turn, element)}>
    {view.system !== null && <div className="dsystem" role="separator">{view.system}</div>}
    {view.prompt !== null && <Prompt sources={view.sources} turn={turn} html={view.prompt} mentions={view.mentions} origin={origin} fresh={view.fresh} locked={locked} onShown={() => setView(turn, { fresh: false })} />}
    {view.steered && <div className="dmuted dsteered">Sent during the reply</div>}
    {view.pictures && <PromptPictures images={view.pictures} turnIndex={turnIndex} promptText={promptText} />}
    {view.files && <div className="dachips"><Files files={view.files} /></div>}
    {view.at !== null && <MessageTime at={view.at} />}
    {view.work && <WorkFlow sources={view.sources} value={view.work} origin={replyOrigin} posted={posted} />}
    {view.videos.map(video => view.approval?.queryId === video.call ? null : <PendingVideo key={video.call} card={video} />)}
    {view.sent && <HoldPictures value={holdsPictures(replyOrigin)}><SentBox sent={view.sent} live={live.current} /></HoldPictures>}
    {view.sources.length > 0 && <Arriving live={live.current} className="dsources" label="Sources"><Sources items={view.sources} open={url => void invoke("open_url", { url }).catch(() => {})} /></Arriving>}
    {view.memories.length > 0 && <Arriving live={live.current} className="dsources dmemories" label="Memories in context"><MemoryTags items={view.memories} /></Arriving>}
    {view.approval && !docked && <Arriving live={live.current} className="dcard"><Approval key={view.approval.queryId} value={view.approval} docked={false} /></Arriving>}
    {view.answered !== null && <div className="dmuted">{view.answered.said}</div>}
    {view.secret && <SecretCard value={view.secret} />}
    {view.choice && <ChoiceCard value={view.choice} />}
    {view.error !== null && <Arriving live={live.current} className="derrcard"><b>The turn did not finish</b><span>{view.error}</span></Arriving>}
    {view.replies && <Arriving live={live.current} className="dreplies"><Suggestions replies={view.replies.list} send={view.replies.send} /></Arriving>}
    {view.stopped ? <div className="dstoprow"><Stopped value={copied ? { ...view.stopped, retry: null } : view.stopped} />{actions}</div> : actions}
  </div>;
});

/// A part of a turn, which fades in when it comes while the turn is watched.
function Arriving({ live, className, label, children }: { live: boolean; className: string; label?: string; children: ReactNode }) {
  return <div className={className} role={label ? "group" : undefined} aria-label={label} ref={useArrival<HTMLDivElement>(live)}>{children}</div>;
}

const MessageTime = memo(function MessageTime({ at }: { at: number }) {
  const date = new Date(at);
  if (at <= 0 || !Number.isFinite(date.getTime())) return null;

  return <time className="dmessage-time" dateTime={date.toISOString()} title={date.toLocaleString()}>{clock(at)}</time>;
});

/// What a box shows while the user selects text in it: the value from
/// before, until the selection leaves. Without a selection it is `value`,
/// drawn in the same render.
export function useHeld<T>(value: T, box: RefObject<HTMLElement | null>, same: (a: T, b: T) => boolean = Object.is): T {
  const shown = useRef(value);
  const [, resume] = useReducer((n: number) => n + 1, 0);
  const held = !same(shown.current, value) && selecting(box.current);
  const result = held ? shown.current : value;

  useLayoutEffect(() => {
    shown.current = result;
    if (!held) return;
    const check = () => { if (!selecting(box.current)) resume(); };
    document.addEventListener("selectionchange", check);
    return () => document.removeEventListener("selectionchange", check);
  }, [result, held]);

  return result;
}

/// Whether the user is selecting text in `node`.
function selecting(node: HTMLElement | null) {
  const selection = document.getSelection();
  return !!node && !!selection && !selection.isCollapsed && selection.containsNode(node, true);
}

/// Wraps each picked `@Name` in `html` as a clickable reference button, skipping code and links.
function markMentions(html: string, mentions: readonly Mention[]): string {
  if (!mentions.length || !mentions.some(mention => mention.name)) return html;

  const tpl = document.createElement("template");
  tpl.innerHTML = html;
  const walker = document.createTreeWalker(tpl.content, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  let node: Node | null;
  while ((node = walker.nextNode())) {
    if (!node.parentElement?.closest("code, pre, a, button")) nodes.push(node as Text);
  }

  for (const textNode of nodes) {
    const text = textNode.nodeValue ?? "";
    const matches = mentionSpansIn(text, mentions);
    if (!matches.length) continue;

    const fragment = document.createDocumentFragment();
    let at = 0;

    for (const match of matches) {
      if (match.start > at) fragment.append(text.slice(at, match.start));
      const button = document.createElement("button");
      button.type = "button";
      button.className = "dmention-ref";
      button.dataset.mention = String(match.index);
      button.dataset.kind = match.mention.kind;
      button.textContent = text.slice(match.start, match.end);
      fragment.append(button);
      at = match.end;
    }

    if (at < text.length) fragment.append(text.slice(at));
    textNode.replaceWith(fragment);
  }

  return tpl.innerHTML;
}

function openMention(mention: Mention) {
  if (windowHooks) return windowHooks.openMention(mention);
  if (mention.kind === "chat") void openSession(mention.id);
  else if (mention.kind === "picture") openChatPicture(mention.id);
}

/// Strips machine-only `image_gen` and `video_gen` directives and raw `[ymin, xmin, ymax, xmax]`
/// coordinates from a user prompt's rendered HTML while keeping the underlying turn text intact.
function cleanEditDirectivesHtml(html: string): string {
  const cleaned = cleanMediaDirectiveHtml(html);
  if (!cleaned.includes("image 1 (the ")) return cleaned;
  const visible = cleaned.replace(/(?:<br\s*\/?>|\n|<\/p>\s*<p>)?(?:Use image 1|Edit image 1) \(the (?:first attached image|(?:clean )?@picture file_id)\) (?:as the base image and image 2 to locate the colored|with image_gen, stating only)[\s\S]*?(?=<\/p>|<\/li>|$)/i, "");
  if (visible === cleaned) return cleaned;
  return visible.replace(/(box) \[\d{1,4},\s*\d{1,4},\s*\d{1,4},\s*\d{1,4}\](?=:)/g, "$1");
}

function EditSourceThumb({ fileId, fallbackName }: { fileId: string; fallbackName: string }) {
  const groups = useIterationGroups();
  const hit = findIterationByKey(groups, `file:${fileId}`);
  const iter = hit ? hit.group.iterations[hit.index] : null;
  const mime = iter?.viewerPic.file?.mime ?? "image/png";
  const badge = iter?.badge ?? null;
  const cached = pictureThumbs.get(fileId) ?? pictures.get(fileId);
  const [src, setSrc] = useState<string | null>(typeof cached === "string" ? cached : null);

  useEffect(() => {
    if (typeof cached === "string") {
      setSrc(cached);
      return;
    }
    let active = true;
    void loadPicThumb(fileId, mime).then(url => {
      if (active) setSrc(url);
    });
    return () => { active = false; };
  }, [fileId, mime, cached]);

  return <button
    type="button"
    className="dedit-source"
    aria-label={badge ? `Open edited picture (${badge})` : `Open ${fallbackName}`}
    title={badge ? `Edited ${badge} (click to view)` : `Open ${fallbackName}`}
    onClick={event => {
      event.stopPropagation();
      openChatPicture(fileId, false);
    }}
    onContextMenu={event => {
      if (MOBILE) return;
      openMenu(event.nativeEvent, fallbackName || "Picture", [
        { label: "Open", on: () => openChatPicture(fileId, false) },
        { label: "Open in side panel", on: () => openChatPictureInSidePanel(fileId) },
      ]);
    }}
  >
    {src ? <img src={src} alt="" /> : <span className="dedit-source-ph" />}
    {badge && <span className="dedit-source-badge">{badge}</span>}
  </button>;
}

function StructuredEditPrompt({
  edits,
  pictureMention,
}: {
  edits: readonly DisplayedEditItem[];
  pictureMention: Mention | null;
}) {
  return <div className="dedit-prompt">
    {pictureMention && <EditSourceThumb fileId={pictureMention.id} fallbackName={pictureMention.name} />}
    <div className="dedit-lines">
      {edits.map((item, index) => <div key={index} className="dedit-line">
        {item.color && <i
          className="dedit-dot"
          style={{ background: item.color.stroke }}
          title={`${item.color.label} mark`}
          aria-hidden="true"
        />}
        <span>{item.text}</span>
      </div>)}
    </div>
  </div>;
}

/// What the user said, or the person who shared the chat. A prompt sent just now fades in once.
/// Edit opens the user's own as a field in its place.
function Prompt({ sources, turn, html, mentions, origin, fresh, locked, onShown }: { sources: readonly Source[]; turn: Turn; html: string; mentions: readonly Mention[]; origin: TextOrigin; fresh: boolean; locked: boolean; onShown(): void }) {
  const box = useArrival<HTMLDivElement>(fresh);
  const rawQuestion = turnState(turn).question ?? "";
  const structuredEdits = useMemo(
    () => (origin === "shared" ? null : parseDisplayedImageEdit(rawQuestion)),
    [origin, rawQuestion],
  );
  const pictureMention = useMemo(
    () => mentions.find(m => m.kind === "picture") ?? null,
    [mentions],
  );
  const safe = useMemo(
    () => {
      const content = cleanEditDirectivesHtml(drawnHtml(html, origin));
      return markMentions(origin === "own" ? messageLinks(content, sources, "user") : content, mentions);
    },
    [html, origin, mentions, sources],
  );
  const shown = useHeld(safe, box);
  const theirs = origin === "shared";
  const [editing, setEditing] = useState(false);
  if (editing) return <PromptEditor turn={turn} locked={locked} close={() => setEditing(false)} />;
  return <div className={`dcoderen user md${fresh ? " fresh" : ""}`} ref={box} onAnimationEnd={event => { if (fresh && event.target === event.currentTarget) onShown(); }} onClick={event => {
    const ref = (event.target as Element | null)?.closest<HTMLElement>(".dmention-ref");
    if (!ref) return;
    const mention = mentions[Number(ref.dataset.mention)];
    if (mention) openMention(mention);
  }}><b>{theirs ? "Them" : "You"}</b>{structuredEdits
    ? <div className="said"><StructuredEditPrompt edits={structuredEdits} pictureMention={pictureMention} /></div>
    : <div className="said" dangerouslySetInnerHTML={{ __html: shown }} />}{!locked && !theirs && <button type="button" className="dcopy dprompt-edit-open" data-act="editPrompt" aria-label="Edit message" title="Edit" onClick={() => setEditing(true)}><Icon name="edit" /></button>}</div>;
}

/// What the turn did and wrote, in order: boxes of thoughts and tool calls
/// between its texts and answered questions, each under the line that folds
/// it. The heading heads the first box, the live line ends the last, or
/// follows the text or question that came after it. While the turn writes
/// its last text, a caret breathes at that text's end.
function WorkFlow({ value, origin, sources, posted }: { sources: readonly Source[]; value: WorkView; origin: TextOrigin; posted: boolean }) {
  const endsInText = value.blocks.at(-1)?.kind === "text";
  const trailing = value.live !== null && value.blocks.at(-1)?.kind !== "work";
  const writing = value.running && value.live === null && endsInText;
  const lastWork = trailing ? -1 : value.blocks.findLastIndex(block => block.kind === "work");
  const last = value.blocks.length - 1;
  const draw = (block: WorkBlock, index: number) => {
    switch (block.kind) {
      case "text": return <Reply sources={sources} key={block.key} html={block.html} origin={origin} face={block.face && origin !== "shared" && !posted} whole={posted} writing={writing && index === last} last={index === last} running={value.running && index === last} />;
      case "choice": return <AnsweredChoiceCard key={block.key} choice={block.choice} />;
      case "work": return <WorkBox key={block.key} box={block.key} work={value} rows={block.rows} heading={index === 0 && !posted ? value.heading : null} fold={block.fold} live={index === lastWork ? value.live : null} />;
    }
  };
  return <>{value.blocks.map(draw)}
    {trailing && <WorkBox key="live" box="live" work={value} rows={NO_ROWS} heading={null} fold={null} live={value.live} />}</>;
}
const NO_ROWS: readonly WorkRow[] = [];

/// A text the turn wrote, as sanitized markup. It is set only when it
/// changes, so pictures filled in it stay, and waits while the user selects
/// in it. Thingy's face sits beside the turn's first text. The text sits
/// in a block, not a `display: contents` box: WebKit finds no paragraph end
/// through one, so a triple click ran on into the next blocks. While it is
/// written it types out, and goes on to its end unless something follows it.
const Reply = memo(function Reply({ html: written, sources, origin, face, whole, writing, last, running }: { sources: readonly Source[]; html: string; origin: TextOrigin; face: boolean; whole: boolean; writing: boolean; last: boolean; running: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const held = holdsPictures(origin);
  const html = useMemo(() => {
    const content = drawnHtml(written, origin);
    return origin === "own" ? messageLinks(content, sources, "assistant") : content;
  }, [written, origin, sources]);

  useLayoutEffect(() => {
    if (!box.current) return;
    if (last && (writing || typing.has(box.current))) typeHtml(box.current, html, held);
    else { stopTyping(box.current); showHtml(box.current, html, held, writing); }
  }, [html, held, writing, last]);
  useLayoutEffect(() => {
    const element = box.current;
    return () => { if (element) { stopTyping(element); dropOpenUi(element); dropCodeBlocks(element); } };
  }, []);

  // A webhook's post reads whole, never folded to one item or section at a time.
  const unfolded = useRef<HTMLDivElement>(null);
  const parts = useReplySections(whole ? unfolded : box, running);
  const items = useReplyItems(whole ? unfolded : box);

  return <div className={`dcoderen agent md${writing ? " writing" : ""}${running ? " running" : ""}${parts ? " sectioned" : ""}`}>
    {face && <ReplyFace />}
    {parts && <SectionList parts={parts} running={running} />}
    {items && <ItemPicker parts={items} running={running} />}
    <div className="dreplytext" ref={box} />
  </div>;
});

/// Thingy's face beside a reply, still: only the prompt's face moves. The simple look shows it.
function ReplyFace() {
  return <AvatarFace mood="idle" className="dreplyface" still />;
}

/// A reply being typed: its newest markup, whether it is held, how much of its text shows and
/// the frame that types on, `null` once all of it shows in full color.
interface Typing { html: string; held: boolean; total: number; shown: number; at: number; frame: number | null }
const typing = new WeakMap<HTMLElement, Typing>();

function stopTyping(el: HTMLElement) {
  const now = typing.get(el);
  if (now?.frame != null) cancelAnimationFrame(now.frame);
  typing.delete(el);
  endTextFade(el);
}

/// Types the text new in `html` out in `el`, each word fading in. Off screen, with Reduce motion
/// or under a selection it shows as `showHtml` does.
function typeHtml(el: HTMLElement, html: string, held: boolean) {
  const now = typing.get(el) ?? { html, held, total: 0, shown: 0, at: 0, frame: null };
  typing.set(el, now);
  now.html = html;
  now.held = held;
  now.total = textLength(html);
  now.shown = Math.min(now.shown, now.total);
  if (now.frame !== null) return;

  const step = () => {
    now.frame = null;
    const at = performance.now();

    if (!paneShown() || !el.isConnected || reducedMotion() || selecting(el)) {
      showHtml(el, now.html, now.held, true);
      now.shown = now.total;
      endTextFade(el);
      return;
    }

    waiting.delete(el);
    now.shown = typeOn(now.shown, now.total, at - now.at);
    now.at = at;

    const whole = now.shown >= now.total;
    if (whole) showHtml(el, now.html, now.held, true);
    else keepingScroll(el, () => { patchHtml(el, now.html, Math.floor(now.shown)); written.set(el, { html: null, held: now.held }); drawOpenUi(el, answerFromBlock, now.held); drawCodeBlocks(el, { streaming: true, held: now.held }); });

    const fading = fadeNewText(el, at);
    if (whole && !fading) return;
    now.frame = requestAnimationFrame(step);
  };

  // The first characters show with the update that brought them.
  now.at = performance.now() - 1000 / 60;
  step();
}

/// What each text shows, `null` while only part of it does, and what waits for a selection to leave.
const written = new WeakMap<HTMLElement, { html: string | null; held: boolean }>(), waiting = new WeakMap<HTMLElement, { html: string; held: boolean }>();

/// Runs `write`, which replaces what `el` holds, and keeps its log where the
/// reader left it. When a layout is still due as the old nodes go, WebKit
/// lays the log out without them and pulls it up to the shorter end. Reading
/// the scroll first settles that layout; a log pulled up anyway goes back.
function keepingScroll(el: HTMLElement, write: () => void) {
  const log = el.closest(".dbody");
  const top = log?.scrollTop ?? 0;

  write();

  if (log && log.scrollTop < top) log.scrollTop = top;
}

/// Puts sanitized `html` in `el`, unless it shows it already. While the
/// user selects in `el` the newest waits until the selection leaves, but a text that is held
/// from now on does not wait.
export function showHtml(el: HTMLElement, html: string, held: boolean, streaming = false) {
  const shown = written.get(el);
  if (!selecting(el) || (held && shown && !shown.held)) {
    waiting.delete(el);
    if (shown?.html !== html || shown.held !== held) keepingScroll(el, () => { patchHtml(el, html); written.set(el, { html, held }); drawOpenUi(el, answerFromBlock, held); drawCodeBlocks(el, { streaming, held }); });
    return;
  }

  if (!waiting.has(el)) {
    const resume = () => {
      const next = waiting.get(el);
      if (next === undefined || !el.isConnected) { waiting.delete(el); document.removeEventListener("selectionchange", resume); return; }
      if (selecting(el)) return;
      document.removeEventListener("selectionchange", resume);
      showHtml(el, next.html, next.held);
    };
    document.addEventListener("selectionchange", resume);
  }

  waiting.set(el, { html, held });
}

/// A button or a form in an OpenUI block sends its text as the next prompt
/// of the open chat, as typing it and pressing Return does. What the user
/// had typed stays in the field.
function answerFromBlock(text: string) {
  const draft = chatAsk.current?.value ?? "";
  void send(text);
  if (draft) setAsk(draft);
}

interface WorkBoxValue { rows: readonly WorkRow[]; heading: TurnHeading | null; fold: TurnHeading | null; live: WorkLive | null }

/// A box of the turn's thoughts and tool calls, under the line that folds
/// it, held while the user selects in it.
function WorkBox({ work, box: name, ...value }: WorkBoxValue & { work: WorkView; box: string }) {
  const box = useRef<HTMLDivElement>(null);
  const shown = useHeld(value, box, (a, b) => a.rows === b.rows && a.heading === b.heading && a.fold === b.fold && a.live === b.live);
  useLayoutEffect(() => {
    if (box.current) attachLive(box.current, work.touched);
    tickClocks();
  }, [shown]);
  if (!shown.heading && !shown.fold && !shown.rows.length && !shown.live) return null;

  const drawRow = (row: WorkRow): ReactNode => {
    switch (row.kind) {
      case "thinking": return <Thought key={row.thought.key} value={row.thought} onToggle={open => work.toggleThought(row.thought.index, open)} />;
      case "agents": return <AgentsCard key={row.key} steps={row.steps} />;
      case "tool": return <WorkStepRow key={row.step.key} step={row.step} />;
      case "tools": return <WorkStepsRow key={row.group.key} group={row.group} />;
      case "script": return <div key={row.step.key} className="dscript"><WorkStepRow step={row.step} /><div className="in" role="group" aria-label="Calls the script made">{row.calls.map(drawRow)}</div></div>;
    }
  };

  return <div className="tools dcoderlog" data-key={work.key} ref={box}>
    {shown.heading && <AgentTurnHeading value={shown.heading} />}
    {shown.fold && <AgentTurnHeading value={shown.fold} onToggle={() => work.toggleSteps(name)} />}
    {shown.rows.map(drawRow)}
    {shown.live && <LiveLineView value={shown.live} />}
  </div>;
}

function SentBox({ sent, live }: { sent: Sent; live: boolean }) {
  const box = useRef<HTMLDivElement>(null), seen = useRef(new WeakSet<Element>());
  const shownPictureIds = useMemo(
    () => new Set(sent.pictures.flatMap(pic => pic.file ? [pic.file.id] : [])),
    [sent.pictures],
  );
  const items = useMemo(
    () => sent.items.filter(item => item.kind !== "file" || !shownPictureIds.has(item.file.id)),
    [sent.items, shownPictureIds],
  );
  useLayoutEffect(() => {
    for (const item of box.current?.children ?? []) {
      if (live && !seen.current.has(item) && item instanceof HTMLElement) fadeIn(item);
      seen.current.add(item);
    }
  }, [sent]);
  if (sent.pictures.length === 0 && items.length === 0) return null;
  return <div className="files dgrid6" ref={box}>
    {sent.pictures.length > 0 && <div className="drpics"><ReplyPictures images={sent.pictures} /></div>}
    {items.map((item, index) => <SentPart key={`${item.kind}:${index}`} item={item} live={live} shownPictureIds={shownPictureIds} />)}
  </div>;
}

function SentPart({ item, live, shownPictureIds }: { item: SentItem; live: boolean; shownPictureIds: ReadonlySet<string> }) {
  switch (item.kind) {
    case "products": return item.cards.kind === "products" ? <ProductCards cards={item.cards.cards} /> : <Html html={item.cards.html} />;
    case "file": return <SentFileCard file={item.file} video={item.video} preload={live && item.video !== null} />;
    case "chart": return <div className="dchart"><ChartView initial={item.chart} /></div>;
    case "map": return <PlacesMap map={item.map} />;
    case "trip": return <TripView trip={item.trip} />;
    case "location": return <LocationAsk />;
    case "route": return <div className="dchart droute"><RouteView callId={item.callId} /></div>;
    case "shown": return <ShownView callId={item.callId} File={SentFileCard} Pictures={ReplyPictures} skipFileIds={shownPictureIds} />;
  }
}

/// The places of an `open_maps` call. The first, the nearest, starts picked.
function PlacesMap({ map }: { map: MapCard }) {
  const [picked, pick] = useState("0");
  const pins = useMemo(() => map.pins.map((pin, index) => ({
    id: String(index), label: pin.label, lat: pin.latitude, lng: pin.longitude, detail: pinDetail(pin), tone: null,
  })), [map]);

  return <OpenUiMap pins={pins} selectedId={picked} onSelect={pick} title={map.title || null} height={280}
    onOpenUrl={url => void invoke("open_url", { url }).catch(() => {})} />;
}

/// A `show_route` call's trip: its stops and legs on a map, then each leg.
function TripView({ trip }: { trip: TripCard }) {
  const [picked, pick] = useState<string | null>(null);
  const { pins, lines } = useMemo(() => {
    const path = tripPath(trip.stops);
    // A round trip comes back to a stop it already has.
    const pins = trip.stops.flatMap((stop, index) => {
      const first = trip.stops.findIndex(other => other.latitude === stop.latitude && other.longitude === stop.longitude);
      const [lng, lat] = path[index];
      return first === index ? [{ id: String(index), label: stopName(stop), lat, lng, detail: null, tone: null }] : [];
    });
    const lines = trip.legs.map(({ mode }, index): MapLine => ({
      from: path[index], to: path[index + 1], shape: mode === "flight" ? "curve" : mode === "walk" ? "dots" : "straight",
    }));
    return { pins, lines };
  }, [trip]);
  const title = `${trip.stops[0].label} to ${trip.stops[trip.stops.length - 1].label}`;

  return <div className="dtrip">
    <OpenUiMap pins={pins} lines={lines} selectedId={picked} onSelect={pick} title={title} height={280}
      onOpenUrl={url => void invoke("open_url", { url }).catch(() => {})} />
    <ol aria-label="Legs">{trip.legs.map((leg, index) => {
      const detail = legDetail(leg);
      return <li key={index}>
        <span role="img" aria-label={TRIP_MODE_NAMES[leg.mode]} title={TRIP_MODE_NAMES[leg.mode]}><Icon name={leg.mode === "other" ? "pin" : leg.mode} /></span>
        <span><b>{stopName(trip.stops[index])} to {stopName(trip.stops[index + 1])}</b>{detail && <small>{detail}</small>}</span>
      </li>;
    })}</ol>
  </div>;
}

const TRIP_MODE_NAMES: Record<TripMode, string> = {
  flight: "Flight", train: "Train", bus: "Bus", car: "Car", ferry: "Ferry", bicycle: "Bicycle", walk: "Walk", other: "Travel",
};

function stopName(stop: TripStop): string {
  return stop.code ? `${stop.label} (${stop.code})` : stop.label;
}

/// Asks for the phone's location where it was missed. Draws nothing on a
/// computer, or once the phone shares it.
function LocationAsk() {
  const [state, setState] = useState<{ kind: "hidden" | "ask" | "asking" } | { kind: "refused"; why: string }>({ kind: "hidden" });
  useEffect(() => {
    let active = true;
    void invoke<unknown>("location_sharing").then(shared => { if (active && shared === false) setState({ kind: "ask" }); }, () => {});
    return () => { active = false; };
  }, []);

  if (state.kind === "hidden") return null;

  const allow = async () => {
    setState({ kind: "asking" });

    try {
      await invoke("set_location_sharing", { on: true });
      setState({ kind: "hidden" });
      void send("I allowed location. Try again.");
    } catch (error) {
      setState({ kind: "refused", why: String(error) });
    }
  };

  return <div className="dcard" role="group" aria-label="Location">
    <div className="head"><b>Thingy needs your location for this</b></div>
    {state.kind === "refused" && <div className="dmuted" role="alert" style={{ padding: "4px 16px 0" }}>{state.why}</div>}
    <div className="acts"><button type="button" className="dbtn" disabled={state.kind === "asking"} onClick={event => { event.stopPropagation(); void allow(); }}>Allow location</button></div>
  </div>;
}

function Stopped({ value }: { value: StoppedView }) {
  if (value.message === null && !value.retry) return null;

  return <div className="dmuted dstopped">{value.message}{value.retry && <button type="button" className="dbtn quiet small" data-act="retry" aria-label="Retry" title="Retry" onClick={event => { event.stopPropagation(); value.retry?.(); }}><Icon name="sync" /></button>}</div>;
}

// ---------- Parts ----------

const Html = memo(function Html({ html }: { html: string }) {
  const held = useContext(HoldPictures), safe = useMemo(() => drawnHtml(html, held ? "beside_shared" : "own"), [html, held]);
  return <span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: safe }} />;
});
/// A product's picture over its placeholder once loaded; a broken one
/// leaves the placeholder.
function ProductImage({ url }: { url: string }) {
  const [state, setState] = useState<"loading" | "shown" | "broken">("loading");
  return <span className="dprod-img">{state !== "broken" && <img src={url} alt="" loading="lazy" className={state === "shown" ? "on" : undefined} onLoad={() => setState("shown")} onError={() => setState("broken")} />}</span>;
}
/// Copies a product's link, then shows a check for a moment.
function CopyLink({ url }: { url: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1200);
    return () => clearTimeout(timer);
  }, [copied]);
  return <button className="dprod-copy" aria-label="Copy link" onClick={event => { event.preventDefault(); event.stopPropagation(); void writeClipboard(url).then(() => setCopied(true), error => console.warn(error)); }}>{copied ? <Icon name="check" /> : <Icon name="copy" />}</button>;
}
/// The same markup as a reply's ```product blocks, which Rust writes.
const ProductCards = memo(function ProductCards({ cards }: { cards: ProductCard[] }) {
  return <div className="dprods">{cards.map((card, index) => <Product key={index} card={card} />)}</div>;
});
function Product({ card }: { card: ProductCard }) {
  const held = useContext(HoldPictures), place = useHeldPicture(card.image, card.title), url = held ? webUrl(card.url) : null;
  return <div className="dprod">
    {place}
    <a className="dprod-card" href={card.url} aria-label={card.label}>
      {card.image !== null && !place && <ProductImage url={card.image} />}
      <span className="dprod-info"><span className="dprod-store">{card.store}</span><span className="dprod-title">{card.title}</span>
        {card.price !== null ? <span className="dprod-price"><b>{card.price}</b>{card.was !== null && <s>{card.was}</s>}</span> : <span className="dprod-meta">See price on the site</span>}
        {card.meta !== null && <span className="dprod-meta">{card.meta}</span>}
        {url && <small className="dlinkto">{shownAddress(url).text}</small>}</span>
    </a>
    <CopyLink url={card.url} />
  </div>;
}
function useRootStudioFlightBadge(rootKey: string | null): string | null {
  return useStore(studioFlights, state => {
    if (!rootKey) return null;
    for (const flight of Object.values(state.flights)) {
      if (flight.rootKey === rootKey) return flight.nextBadge;
    }
    return null;
  });
}

function ReplyPicture({ image, images, index }: { image: SentImage; images: readonly SentImage[]; index: number }) {
  const baseFile = image.file, held = useHeldFile(baseFile ?? null), place = useHeldPicture(baseFile ? null : image.url, image.caption);
  const groups = useIterationGroups();
  const hit = baseFile && !held ? findIterationByKey(groups, `file:${baseFile.id}`) : null;
  const { hidden } = useIterationPrefs(hit?.group ?? null);
  const resolvedEntry = useMemo(() => {
    if (!hit || hit.group.iterations.length === 0) return null;
    if (hit.group.iterations.length <= 1) {
      return { item: hit.group.iterations[hit.index], index: hit.index };
    }
    const visible = visibleGroupIterations(hit.group, hidden).visible;
    return visible.at(-1) ?? {
      item: hit.group.iterations[hit.group.iterations.length - 1],
      index: hit.group.iterations.length - 1,
    };
  }, [hit, hidden]);
  const activeIteration = resolvedEntry?.item ?? null;
  const activeIndex = resolvedEntry?.index ?? 0;
  const file = (!held && activeIteration?.viewerPic.file) ? activeIteration.viewerPic.file : baseFile;
  const compareIteration = hit && activeIteration && activeIteration.step > 0
    ? ((activeIteration.parentKey
      ? hit.group.iterations.find(it => it.key === activeIteration.parentKey)
      : null) ?? (activeIndex > 0 ? hit.group.iterations[activeIndex - 1] : null))
    : null;
  const totalVersions = hit && hit.group.iterations.length > 1 ? hit.group.iterations.length : 0;
  const runningBadge = useRootStudioFlightBadge(
    !held ? (hit?.group.rootKey ?? (baseFile ? `file:${baseFile.id}` : null)) : null,
  );
  const generatedMeta = useMemo(() => (held ? null : parseGeneratedMeta(image.generated)), [held, image.generated]);
  const usage = useMemo(() => formatImageUsage(activeIteration ?? generatedMeta, true), [activeIteration, generatedMeta]);

  const [src, setSrc] = useState<string | null>(file ? null : (image.url ?? null));
  const [compareSrc, setCompareSrc] = useState<string | null>(null);
  const [wantsCompare, setWantsCompare] = useState(false);
  const [holdingCompare, setHoldingCompare] = useState(false);
  const [gone, setGone] = useState(false), [waiting, setWaiting] = useState(true);

  useEffect(() => {
    if (!file) return;
    let active = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;
    setGone(false);

    const attempt = (retriesLeft: number) => {
      void loadPicThumb(file.id, file.mime).then(url => {
        if (!active) return;
        if (url) {
          setSrc(url);
          setGone(false);
        } else if (isPicGone(file.id) || retriesLeft <= 0) {
          setGone(true);
        } else {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1200);
        }
      });
    };

    attempt(2);
    return () => {
      active = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [file?.id, file?.mime]);

  const compareFile = compareIteration?.viewerPic.file ?? null;
  const compareDirectUrl = compareFile ? null : (compareIteration?.viewerPic.url ?? null);
  useEffect(() => {
    setCompareSrc(null);
    setWantsCompare(false);
    setHoldingCompare(false);
  }, [compareIteration?.key, held]);

  useEffect(() => {
    if (!compareIteration || held || (!wantsCompare && !holdingCompare)) return;
    if (!compareFile) {
      setCompareSrc(compareDirectUrl);
      return;
    }
    if (compareSrc !== null) return;
    let active = true;
    void loadPicThumb(compareFile.id, compareFile.mime).then(url => {
      if (active) setCompareSrc(url);
    });
    return () => { active = false; };
  }, [compareIteration?.key, compareFile?.id, compareFile?.mime, compareDirectUrl, compareSrc, held, wantsCompare, holdingCompare]);

  if (place) return place;
  if (gone) return <span className="drpic gone">{GONE_PIC}</span>;
  const name = file?.name ?? "";
  const open = () => {
    if (held) openViewer([image], 0);
    else if (file && hit) openChatPicture(file.id, false);
    else openPictureWithIterations(images, index, false, true);
  };
  const openSide = () => {
    if (held) openViewer([image], 0);
    else if (file && hit) openChatPictureInSidePanel(file.id);
    else openPictureInSidePanel(images, index, true);
  };
  const edit = () => {
    if (file && hit) openChatPicture(file.id, true);
    else openPictureWithIterations(images, index, true, true);
  };
  const displayedSrc = holdingCompare && compareSrc ? compareSrc : src;

  return <span
    className={`drpic${waiting ? " wait" : ""}`}
    onContextMenu={event => {
      if (MOBILE || held) return;
      const canRetry = Boolean(file && hit && canRetryIteration(hit.group, activeIteration));
      openMenu(event.nativeEvent, name || image.caption || "Picture", [
        { label: "Open", on: open },
        { label: "Open in side panel", on: openSide },
        ...(canRetry && file ? [
          { label: "Retry with another model…", on: () => openChatPictureForRetry(file.id) },
        ] : []),
        ...(file ? [
          { label: "Copy picture", on: () => void copyPic(file) },
          { label: "Save to Downloads", on: () => void savePic(file) },
        ] : []),
      ]);
    }}
  >
    <button className="pic" aria-label={image.caption || name || "Picture"} onClick={open}>{displayedSrc && <img alt="" src={displayedSrc} referrerPolicy={held ? "no-referrer" : undefined} onLoad={() => setWaiting(false)} onError={() => setGone(true)} />}</button>
    {usage && <span className="drpic-usage" title={usage.title}>{[usage.tokensText, usage.costText].filter(Boolean).join(" · ")}</span>}
    {runningBadge ? <button type="button" className="iter-badge running" aria-label={`Generating ${runningBadge}`} onClick={open}><span className="cc-iedit-orbit sm" aria-hidden="true" /><span>{runningBadge}</span></button>
      : (!held && compareIteration && activeIteration ? <button
      type="button"
      className={`iter-badge${holdingCompare ? " holding" : ""}`}
      aria-label={`${activeIteration.badge}, hold to compare with ${compareIteration.badge}`}
      title={`Hold to compare with ${compareIteration.badge}`}
      onPointerEnter={() => setWantsCompare(true)}
      onFocus={() => setWantsCompare(true)}
      onPointerDown={event => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        setWantsCompare(true);
        setHoldingCompare(true);
      }}
      onPointerUp={() => setHoldingCompare(false)}
      onPointerCancel={() => setHoldingCompare(false)}
      onKeyDown={event => {
        if (event.key === " " || event.key === "Enter") {
          setWantsCompare(true);
          setHoldingCompare(true);
        }
      }}
      onKeyUp={event => {
        if (event.key === " " || event.key === "Enter") setHoldingCompare(false);
      }}
      onBlur={() => setHoldingCompare(false)}
    ><CompareSplitIcon /><span>{holdingCompare ? compareIteration.badge : activeIteration.badge}</span></button>
      : totalVersions > 1 && <button type="button" className="iter-badge" aria-label={`${totalVersions} versions`} title="Open stored versions" onClick={open}>{activeIteration ? `${activeIteration.badge} · ${totalVersions}` : String(totalVersions)}</button>)}
    {!held && <button type="button" className="edit edit-cta" aria-label={name ? `Edit ${name}` : "Edit picture"} title="Edit image" onClick={edit}><Icon name="edit" size={13} /></button>}
    {file && <button className="save" aria-label={`Save ${name}`} title="Save to Downloads" onClick={() => void savePic(file)} dangerouslySetInnerHTML={{ __html: ICON.save }} />}
  </span>;
}
const MAX_ALBUM_TILES = 4;

function ReplyAlbumTile({
  image,
  images,
  index,
  extraCount,
  onDownloadZip,
}: {
  image: SentImage;
  images: readonly SentImage[];
  index: number;
  extraCount: number;
  onDownloadZip(): void;
}) {
  const baseFile = image.file;
  const held = useHeldFile(baseFile ?? null);
  const groups = useIterationGroups();
  const hit = baseFile && !held ? findIterationByKey(groups, `file:${baseFile.id}`) : null;
  const { hidden } = useIterationPrefs(hit?.group ?? null);
  const resolvedEntry = useMemo(() => {
    if (!hit || hit.group.iterations.length === 0) return null;
    if (hit.group.iterations.length <= 1) {
      return { item: hit.group.iterations[hit.index], index: hit.index };
    }
    const visible = visibleGroupIterations(hit.group, hidden).visible;
    return visible.at(-1) ?? {
      item: hit.group.iterations[hit.group.iterations.length - 1],
      index: hit.group.iterations.length - 1,
    };
  }, [hit, hidden]);
  const activeIteration = resolvedEntry?.item ?? null;
  const activeIndex = resolvedEntry?.index ?? 0;
  const file = (!held && activeIteration?.viewerPic.file) ? activeIteration.viewerPic.file : baseFile;
  const directUrl: string | null = file ? null : (activeIteration?.viewerPic.url ?? image.url ?? null);
  const compareIteration = hit && activeIteration && activeIteration.step > 0
    ? ((activeIteration.parentKey
      ? hit.group.iterations.find(it => it.key === activeIteration.parentKey)
      : null) ?? (activeIndex > 0 ? hit.group.iterations[activeIndex - 1] : null))
    : null;
  const totalVersions = hit && hit.group.iterations.length > 1 ? hit.group.iterations.length : 0;
  const runningBadge = useRootStudioFlightBadge(
    !held ? (hit?.group.rootKey ?? (baseFile ? `file:${baseFile.id}` : null)) : null,
  );

  const [src, setSrc] = useState<string | null>(directUrl);
  const [compareSrc, setCompareSrc] = useState<string | null>(null);
  const [wantsCompare, setWantsCompare] = useState(false);
  const [holdingCompare, setHoldingCompare] = useState(false);
  const [gone, setGone] = useState(false);
  const [waiting, setWaiting] = useState(true);

  useEffect(() => {
    if (!file) {
      setSrc(directUrl);
      setGone(false);
      return;
    }
    let active = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;
    setGone(false);

    const attempt = (retriesLeft: number) => {
      void loadPicThumb(file.id, file.mime).then(url => {
        if (!active) return;
        if (url) {
          setSrc(url);
          setGone(false);
        } else if (isPicGone(file.id) || retriesLeft <= 0) {
          setGone(true);
        } else {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1200);
        }
      });
    };

    attempt(2);
    return () => {
      active = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [file?.id, file?.mime, directUrl]);

  const compareFile = compareIteration?.viewerPic.file ?? null;
  const compareDirectUrl = compareFile ? null : (compareIteration?.viewerPic.url ?? null);
  useEffect(() => {
    setCompareSrc(null);
    setWantsCompare(false);
    setHoldingCompare(false);
  }, [compareIteration?.key, held]);

  useEffect(() => {
    if (!compareIteration || held || (!wantsCompare && !holdingCompare)) return;
    if (!compareFile) {
      setCompareSrc(compareDirectUrl);
      return;
    }
    if (compareSrc !== null) return;
    let active = true;
    void loadPicThumb(compareFile.id, compareFile.mime).then(url => {
      if (active) setCompareSrc(url);
    });
    return () => { active = false; };
  }, [compareIteration?.key, compareFile?.id, compareFile?.mime, compareDirectUrl, compareSrc, held, wantsCompare, holdingCompare]);

  const name = file?.name ?? "";
  const open = () => openAlbumPicture(images, index, false);
  const edit = () => openAlbumPicture(images, index, true);
  const openSide = () => {
    if (file && hit) openChatPictureInSidePanel(file.id);
    else openPictureInSidePanel(images, index, true);
  };
  const displayedSrc = holdingCompare && compareSrc ? compareSrc : src;

  return <span
    className={`cc-album-tile${waiting && !gone ? " wait" : ""}${gone ? " gone" : ""}`}
    data-album-tile={index}
    onContextMenu={event => {
      if (MOBILE || held) return;
      const canRetry = Boolean(file && hit && canRetryIteration(hit.group, activeIteration));
      openMenu(event.nativeEvent, name || image.caption || `Photo ${index + 1}`, [
        { label: "Open", on: open },
        { label: "Open in side panel", on: openSide },
        ...(canRetry && file ? [
          { label: "Retry with another model…", on: () => openChatPictureForRetry(file.id) },
        ] : []),
        ...(file ? [
          { label: "Copy picture", on: () => void copyPic(file) },
          { label: "Save to Downloads", on: () => void savePic(file) },
        ] : []),
        { label: "Download ZIP", on: onDownloadZip },
      ]);
    }}
  >
    <button
      type="button"
      className="pic"
      aria-label={extraCount > 0
        ? `Open photo ${index + 1} of ${images.length} (+${extraCount} more)`
        : (image.caption || name || `Photo ${index + 1} of ${images.length}`)}
      onClick={open}
    >
      {gone
        ? <span className="cc-album-gone">{GONE_PIC}</span>
        : (displayedSrc && <img
            alt=""
            src={displayedSrc}
            onLoad={() => setWaiting(false)}
            onError={() => setGone(true)}
          />)}
      {extraCount > 0 && <span className="cc-album-more" aria-hidden="true">{`+${extraCount}`}</span>}
    </button>
    {extraCount === 0 && !gone && (runningBadge ? <button
      type="button"
      className="iter-badge running"
      aria-label={`Generating ${runningBadge}`}
      onClick={open}
    ><span className="cc-iedit-orbit sm" aria-hidden="true" /><span>{runningBadge}</span></button>
      : (!held && compareIteration && activeIteration ? <button
      type="button"
      className={`iter-badge${holdingCompare ? " holding" : ""}`}
      aria-label={`${activeIteration.badge}, hold to compare with ${compareIteration.badge}`}
      title={`Hold to compare with ${compareIteration.badge}`}
      onPointerEnter={() => setWantsCompare(true)}
      onFocus={() => setWantsCompare(true)}
      onPointerDown={event => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        setWantsCompare(true);
        setHoldingCompare(true);
      }}
      onPointerUp={() => setHoldingCompare(false)}
      onPointerCancel={() => setHoldingCompare(false)}
      onKeyDown={event => {
        if (event.key === " " || event.key === "Enter") {
          setWantsCompare(true);
          setHoldingCompare(true);
        }
      }}
      onKeyUp={event => {
        if (event.key === " " || event.key === "Enter") setHoldingCompare(false);
      }}
      onBlur={() => setHoldingCompare(false)}
    ><CompareSplitIcon /><span>{holdingCompare ? compareIteration.badge : activeIteration.badge}</span></button>
      : totalVersions > 1 && <button type="button" className="iter-badge" aria-label={`${totalVersions} versions`} title="Open stored versions" onClick={open}>{activeIteration ? `${activeIteration.badge} · ${totalVersions}` : String(totalVersions)}</button>))}
    {extraCount === 0 && !gone && !held && <button
      type="button"
      className="edit edit-cta"
      aria-label={name ? `Edit ${name}` : `Edit photo ${index + 1}`}
      title="Edit image"
      onClick={edit}
    ><Icon name="edit" size={13} /></button>}
  </span>;
}

function ReplyPhotoAlbum({ images }: { images: readonly SentImage[] }) {
  const groups = useIterationGroups();
  const [zipping, setZipping] = useState(false);
  const layout: "2" | "3" | "4" | "many" = images.length === 2
    ? "2"
    : images.length === 3
      ? "3"
      : images.length === 4
        ? "4"
        : "many";
  const visible = images.slice(0, MAX_ALBUM_TILES);
  const hasGenerated = useMemo(
    () => images.some(img => parseGeneratedMeta(img.generated) !== null),
    [images],
  );

  const onDownloadZip = () => {
    if (zipping) return;
    setZipping(true);
    const items = latestAlbumViewerPics(groups, sentImagesToViewerPics(images));
    void savePicturesZip(items).finally(() => {
      setZipping(false);
    });
  };

  return <div className="cc-album" data-album-count={images.length}>
    <div className="cc-album-grid" data-layout={layout}>
      {visible.map((image, index) => <ReplyAlbumTile
        key={image.file ? image.file.id : `${image.url}:${index}`}
        image={image}
        images={images}
        index={index}
        extraCount={images.length > MAX_ALBUM_TILES && index === MAX_ALBUM_TILES - 1
          ? images.length - (MAX_ALBUM_TILES - 1)
          : 0}
        onDownloadZip={onDownloadZip}
      />)}
    </div>
    <div className="cc-album-bar">
      <span className="cc-album-count">
        <b>{`${images.length} photos`}</b>
        {hasGenerated && <small>Edited</small>}
      </span>
      <button
        type="button"
        className="cc-album-zip"
        data-album="download-zip"
        aria-label="Download ZIP"
        title="Download all photos as a ZIP archive"
        disabled={zipping}
        onClick={onDownloadZip}
      >
        <Icon name="save" size={13} />
        <span>{zipping ? "Saving…" : "Download ZIP"}</span>
      </button>
    </div>
  </div>;
}

const ReplyPictures = memo(function ReplyPictures({ images }: { images: readonly SentImage[] }) {
  const inHeldTurn = useContext(HoldPictures);
  const hasHeldFile = images.some(img => img.file !== undefined && isHeldFile(img.file.id));
  if (!inHeldTurn && !hasHeldFile && images.length >= 2) {
    return <ReplyPhotoAlbum images={images} />;
  }
  return <>{images.map((image, index) => <ReplyPicture key={index} image={image} images={images} index={index} />)}</>;
});
function SentFileCard({ file, video = null, preload = false }: { file: SentFile; video?: VideoInfo | null; preload?: boolean }) {
  const held = useHeldFile(file);
  switch (playableAs(file)) {
    case "audio": return <AudioPlayer file={file} held={held} />;
    case "video": return <VideoPlayer file={file} held={held} info={video} preload={preload} />;
    case null: return isInteractivePage(file, held) ? <InteractivePageCard file={file} /> : <DocumentCard file={file} held={held} />;
  }
}
function InteractivePageIcon() {
  return <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="3" />
    <path d="M15 4v16" opacity=".45" />
    <path d="M6.5 14.5l2.4-2.8 2.1 1.7 2.2-3.4" />
  </svg>;
}
function InteractivePageCard({ file }: { file: SentFile }) {
  const busy = useRef(false);
  const active = useStore(panelKind, state => state.fileId === file.id);
  const [status, setStatus] = useState<{ kind: "idle" } | { kind: "busy" } | { kind: "error"; message: string }>({ kind: "idle" });
  const title = pageTitle(file.name);
  const gone = status.kind === "error" && status.message === GONE;
  const sub = status.kind === "busy" ? "Opening…" : status.kind === "error" ? status.message : active ? "Showing in side panel" : "Interactive view";
  const open = () => {
    if (busy.current || gone) return;
    busy.current = true;
    setStatus({ kind: "busy" });
    void openFile(file, false).then(() => setStatus({ kind: "idle" }), e => setStatus({ kind: "error", message: e instanceof Error ? e.message : String(e) })).finally(() => { busy.current = false; });
  };
  return <button type="button" className={`dfile dpage${active ? " active" : ""}${gone ? " gone" : ""}`} aria-pressed={active} onClick={open}>
    <span className="ic"><InteractivePageIcon /></span>
    <span className="dcol"><span className="nm">{title}</span><span className="sz">{sub}</span></span>
    {!gone && <span className="go">{status.kind === "busy" ? <span className="dspin" /> : <span className="dpill">{active ? "Open" : "View"}</span>}</span>}
  </button>;
}
function DocumentCard({ file, held }: { file: SentFile; held: boolean }) {
  const busy = useRef(false);
  const [status, setStatus] = useState<{ kind: "idle" } | { kind: "busy" } | { kind: "error"; message: string }>({ kind: "idle" });
  const about = [fileKind(file), fileSize(file.size)].filter(Boolean).join(", ");
  const gone = status.kind === "error" && status.message === GONE;
  const text = status.kind === "busy" ? "Downloading…" : status.kind === "error" ? gone ? status.message : `${about}. ${status.message}` : about;
  const open = () => {
    if (busy.current || gone) return;
    busy.current = true;
    setStatus({ kind: "busy" });
    void openFile(file, held).then(() => setStatus({ kind: "idle" }), e => setStatus({ kind: "error", message: e instanceof Error ? e.message : String(e) })).finally(() => { busy.current = false; });
  };
  const pictureMime = !held ? picMime(file) : null;
  const onFileMenu = (event: React.MouseEvent) => {
    if (MOBILE || held || gone || !pictureMime) return;
    openMenu(event.nativeEvent, file.name, [
      { label: "Open", on: open },
      { label: "Open in side panel", on: () => openPanel({ kind: "pictures", pictures: [{ file: { ...file, mime: pictureMime } }], at: 0 }) },
      { label: "Save to Downloads", on: () => void saveSentFile(file) },
    ]);
  };
  const card = <button className={`dfile${gone ? " gone" : ""}`} onClick={open} onContextMenu={onFileMenu}><span className="ic" dangerouslySetInnerHTML={{ __html: ICON.doc }} /><span className="dcol"><span className="nm">{file.name}</span><span className="sz">{text}</span></span>{!gone && <span className="go">{status.kind === "busy" ? <span className="dspin" /> : <span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: ICON.chev }} />}</span>}</button>;
  if (gone) return card;
  return <span className="dfilerow" onContextMenu={onFileMenu}>{card}<button className="dfsave" aria-label={`Save ${file.name}`} title="Save to Downloads" onClick={() => void saveSentFile(file)} dangerouslySetInnerHTML={{ __html: ICON.save }} /></span>;
}
function Picture({ image, versionCount, open, openSide, edit }: { image: PicRef; versionCount: number; open: () => void; openSide: () => void; edit: () => void }) {
  const id = "id" in image ? image.id : null;
  const mime = "id" in image ? image.mime : null;
  const cachedThumb = "id" in image ? pictureThumbs.get(image.id) : undefined;
  const cached = "url" in image
    ? image.url
    : (cachedThumb !== undefined ? cachedThumb : pictures.get(image.id));
  const [loaded, setLoaded] = useState<string | null | Promise<string | null> | undefined>(cached);
  useEffect(() => {
    if (id === null || mime === null) {
      setLoaded("url" in image ? image.url : undefined);
      return;
    }
    const hit = pictureThumbs.get(id) ?? pictures.get(id);
    if (typeof hit === "string" || hit === null) {
      setLoaded(hit);
      return;
    }
    let active = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    const attempt = (retriesLeft: number) => {
      void loadPicThumb(id, mime).then(url => {
        if (!active) return;
        if (url !== null || isPicGone(id) || retriesLeft <= 0) {
          setLoaded(url);
        } else {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1200);
        }
      });
    };

    attempt(2);
    return () => {
      active = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [id, mime, "url" in image ? image.url : ""]);
  if (typeof loaded === "string") {
    return <span
      className="dpicwrap"
      onContextMenu={event => {
        if (MOBILE) return;
        openMenu(event.nativeEvent, "Picture", [
          { label: "Open", on: open },
          { label: "Open in side panel", on: openSide },
          {
            label: "Copy picture",
            on: () => {
              if (id !== null && mime !== null) void copyPic({ id, name: "picture", mime });
              else void copyUrl(loaded);
            },
          },
          {
            label: "Save to Downloads",
            on: () => {
              if (id !== null && mime !== null) void savePic({ id, name: "picture", mime });
              else void saveUrl(loaded, "picture");
            },
          },
        ]);
      }}
    >
      <button className="dpicbtn" aria-label="Open picture" onClick={open}><img className="dpic" src={loaded} alt="" /></button>
      {versionCount > 1 && <button type="button" className="iter-badge" aria-label={`${versionCount} versions`} title={`${versionCount} versions`} onClick={open}><CompareSplitIcon /><span>{versionCount}</span></button>}
      <button type="button" className="edit edit-cta" aria-label="Edit picture" title="Edit image" onClick={edit}><Icon name="edit" size={12} /></button>
    </span>;
  }
  if (loaded === null) return <span className="dpic gone">{GONE_PIC}</span>;
  return <span className="dpic wait" data-id={id} data-mime={mime} />;
}
const PromptPictures = memo(function PromptPictures({ images, turnIndex, promptText }: { images: readonly PicRef[]; turnIndex: number; promptText: string }) {
  const { groups, guideKeys } = useIterationAnalysis();
  const visible = images
    .map((image, i) => ({ image, place: i + 1 }))
    .filter(({ image, place }) => !isTransientGuidePicture(image, turnIndex, place, guideKeys, promptText));

  if (visible.length === 0) return null;

  const collectShown = () => {
    const shown: { viewerPic: ViewerPic; place: number }[] = [];
    for (const item of visible) {
      const image = item.image;
      if ("url" in image) {
        shown.push({ viewerPic: { url: image.url, saves: true, name: `picture-${item.place}` }, place: item.place });
      } else if (typeof pictureThumbs.get(image.id) === "string" || typeof pictures.get(image.id) === "string") {
        shown.push({ viewerPic: { file: { id: image.id, name: `picture-${item.place}`, mime: image.mime } }, place: item.place });
      }
    }
    return shown;
  };

  const open = (place: number, editing: boolean) => {
    const shown = collectShown();
    const index = shown.findIndex(pic => pic.place === place);
    if (index >= 0) openPictureWithIterations(shown.map(pic => pic.viewerPic), index, editing, true);
  };

  const openSide = (place: number) => {
    const shown = collectShown();
    const index = shown.findIndex(pic => pic.place === place);
    if (index >= 0) openPictureInSidePanel(shown.map(pic => pic.viewerPic), index, true);
  };

  return <div className="dpics">{visible.map(({ image, place }) => {
    const fileId = "id" in image ? image.id : null;
    const hit = findIterationByKey(groups, userPictureKey(fileId, turnIndex, place));
    const versionCount = hit ? hit.group.iterations.length : 0;
    return <Picture key={place} image={image} versionCount={versionCount} open={() => open(place, false)} openSide={() => openSide(place)} edit={() => open(place, true)} />;
  })}</div>;
});
const FileChip = memo(function FileChip({ file }: { file: AskFile }) {
  const [error, setError] = useState<string | null>(null);
  const audio = file.mime?.startsWith("audio/");
  const about = [audio ? "Audio" : fileKind(file), fileSize(file.size)].filter(Boolean).join(", ");
  const content = <><span className="ic" dangerouslySetInnerHTML={{ __html: audio ? VOICE_ICON.mic : ICON.doc }} /><span className="dcol0"><span className="nm">{audio ? "Your recording" : file.name}</span><span className="sz">{error ?? about}</span></span></>;
  if (file.id && playableAs({ name: file.name, mime: file.mime ?? "" }) === "audio") return <AudioPlayer file={{ id: file.id, name: file.name, mime: file.mime ?? "", size: file.size }} name={audio ? "Your recording" : file.name} saves={false} held={isHeldFile(file.id)} />;
  if (!file.id) return <span className="dachip" aria-label={audio ? "Open your recording" : undefined}>{content}</span>;
  return <button className={`dachip${error === GONE ? " gone" : ""}`} aria-label={audio ? "Open your recording" : undefined} onClick={() => { if (error !== GONE && file.id) void openFile({ id: file.id, name: file.name, mime: file.mime ?? "", size: file.size }, isHeldFile(file.id)).catch(e => setError(e instanceof Error ? e.message : String(e))); }}>{content}</button>;
});
const Files = memo(function Files({ files }: { files: readonly AskFile[] }) {
  return <>{files.map((file, i) => <FileChip key={i} file={file} />)}</>;
});
const ReplyActionsView = memo(function ReplyActionsView({ value }: { value: ReplyActions }) {
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null), generation = useRef(0);
  useEffect(() => () => { generation.current++; if (timer.current) clearTimeout(timer.current); }, []);
  const copyReply = async (button: HTMLButtonElement) => {
    const mine = ++generation.current;
    if (timer.current) clearTimeout(timer.current);
    const text = replyMarkdown(button.closest(".turn"));
    try { await writeClipboard(text); if (generation.current === mine) setCopyState("copied"); }
    catch { if (generation.current === mine) setCopyState("failed"); }
    if (generation.current === mine) timer.current = setTimeout(() => setCopyState("idle"), 1200);
  };
  const label = copyState === "copied" ? "Copied" : copyState === "failed" ? "Copy failed" : "Copy";
  return <>
    {value.at !== null && <MessageTime at={value.at} />}
    {value.copy && <button className="dcopy" data-act="copyReply" onClick={event => { event.stopPropagation(); void copyReply(event.currentTarget); }}><span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: copyState === "copied" ? ICON.check : COPY_ICON }} />{label}</button>}
    {value.copy && <button className="dcopy" data-act="saveReply" aria-label="Save reply" title="Save reply" onClick={event => { event.stopPropagation(); openSaveReply(event.currentTarget); }}><Icon name="save" size={12} /></button>}
    {value.agent && <span className="dagent" title="The agent that answered">{value.agent}</span>}
  </>;
});
const Approval = memo(function Approval({ value, docked }: { value: ApprovalView; docked: boolean }) {
  const whole = showsAll(value.action), seen = useStore(shownWhole, cards => cards.has(value.queryId));
  return <><div className="head"><AppLogo app={value.app} /><div className="dcol"><b>{value.action}?</b><small>{value.app} asks first</small></div></div>
    <div className="dcard-asks">{whole ? <WholeFields id={value.queryId} fields={value.fields} /> : <ApprovalFields openReader={openReader} fields={value.fields} />}
      <AllParameters json={value.arguments} /></div>
    <ApprovalActions once={value.once} answer={value.answer} shortcuts seen={whole ? seen : null} icons={docked} /></>;
});

/// The approval that waits, on top of the prompt. It opens when it comes while the chat shows, and
/// once answered it stays, out of reach, until it has folded away.
function DockedApproval({ value, host }: { value: ApprovalView | null; host: HTMLElement }) {
  const box = useRef<HTMLDivElement>(null), wasOpen = useRef(value !== null);
  const [shown, setShown] = useState(value);
  if (value !== null && value !== shown) setShown(value);
  const open = value !== null;

  useLayoutEffect(() => {
    const card = box.current, moved = wasOpen.current !== open;
    wasOpen.current = open;
    if (!card || !moved) return;

    if (reducedMotion()) {
      if (!open) setShown(null);
      return;
    }

    const folded = { height: "0px", opacity: 0 }, full = { height: `${card.offsetHeight}px`, opacity: 1 };
    const motion = card.animate(open ? [folded, full] : [full, folded], { duration: 260, easing: "cubic-bezier(.32, .72, 0, 1)", fill: open ? "none" : "forwards" });
    if (!open) motion.onfinish = () => setShown(null);
    return () => motion.cancel();
  }, [open]);

  return shown && createPortal(<div className="dcard" ref={box} inert={!open}><Approval key={shown.queryId} value={shown} docked /></div>, host);
}

/// A running command asking for a secret. The field is left to the browser,
/// so the secret is in no state: it is read once on send, then cleared.
const SecretCard = memo(function SecretCard({ value }: { value: SecretView }) {
  const field = useRef<HTMLInputElement>(null);
  const fieldId = useId(), card = useArrival<HTMLFormElement>(true);
  const notice = phaseNotice(value.phase);
  if (notice !== null) return <div className="dmuted dsecret-done">{notice}</div>;

  const sending = value.phase.kind === "sending";
  const error = value.phase.kind === "asking" ? value.phase.error : null;
  const send = () => {
    const input = field.current;
    if (!input) return;
    const secret = input.value;
    input.value = "";
    value.answer({ kind: "send", secret });
  };
  return <form className="dcard dsecret" ref={card} onSubmit={event => { event.preventDefault(); send(); }}>
    <div className="head"><div className="dcol"><label htmlFor={fieldId}><b>{value.ask.prompt}</b></label><small>{destination(value.ask)}</small></div></div>
    <div className="dsecret-field"><input id={fieldId} ref={field} type="password" autoFocus autoComplete="off" spellCheck={false} disabled={sending} /></div>
    {error !== null && <div className="dsecret-error" role="alert">{error}</div>}
    <div className="acts"><button type="submit" className="dbtn pri" disabled={sending}>Send</button><button type="button" className="dbtn warn" disabled={sending} onClick={() => { if (field.current) field.current.value = ""; value.answer({ kind: "cancel" }); }}>Cancel</button></div>
  </form>;
});
/// A question the run waits on. Each option is a button, numbered for its
/// key; a card that takes several ticks them, then sends. The field takes an
/// answer of the user's own.
const ChoiceCard = memo(function ChoiceCard({ value }: { value: ChoiceView }) {
  const [own, setOwn] = useState("");
  const { ask, phase } = value;
  const questionId = useId(), card = useArrival<HTMLDivElement>(true);
  if (phase.kind === "answered") return <AnsweredChoiceCard choice={answeredChoice(ask, phase.reply)} />;
  if (phase.kind === "gone") return <div className="dmuted dchoice-done">The question was no longer waiting</div>;

  const sending = phase.kind === "sending";
  const selected = phase.kind === "asking" ? phase.selected : [];
  const error = phase.kind === "asking" ? phase.error : null;
  const sendOwn = () => {
    const reply = typed(own);
    if (!reply) return;
    setOwn("");
    value.answer(reply);
  };
  return <div className="dcard dchoice" ref={card} role="group" aria-labelledby={questionId} data-waiting="">
    <div className="head"><b id={questionId}>{ask.question}</b></div>
    <div className="dchoice-options">{ask.options.map((option, index) => <button key={`${index}:${option.label}`} type="button" className="dbtn dchoice-option" aria-pressed={ask.multi_select ? selected.includes(index) : undefined} disabled={sending} onClick={() => value.press(index)}>
      <kbd>{index + 1}</kbd><span className="dcol"><span>{option.label}</span>{option.description && <small>{option.description}</small>}</span>
    </button>)}</div>
    {error !== null && <div className="dchoice-error" role="alert">{error}</div>}
    <form className="acts" onSubmit={event => { event.preventDefault(); sendOwn(); }}>
      <input className="dchoice-own" aria-label="Your own answer" placeholder="Or type your own answer" value={own} disabled={sending} onChange={event => setOwn(event.target.value)} />
      {ask.multi_select && <button type="button" className="dbtn pri" disabled={sending || !selected.length} onClick={() => value.answer({ kind: "picked", options: selected })}>Send</button>}
    </form>
  </div>;
});
/// A question the user answered, with the answer. It opens to its options, theirs marked.
const AnsweredChoiceCard = memo(function AnsweredChoiceCard({ choice }: { choice: AnsweredChoice }) {
  return <details className="dcard dchoice dchoice-answered">
    <summary><b>{choice.question}</b><span className="cv"><Icon name="chev" /></span><span className="dchoice-answer">{answerLine(choice)}</span></summary>
    <div className="dchoice-options">{choice.options.map((option, index) => <button key={`${index}:${option.label}`} type="button" className="dbtn dchoice-option" aria-pressed={choice.picked.includes(option.label)} disabled>
      <span className="dcol"><span>{option.label}</span>{option.description && <small>{option.description}</small>}</span>
    </button>)}</div>
  </details>;
});
const Suggestions = memo(function Suggestions({ replies, send }: { replies: readonly string[]; send: (text: string) => void }) {
  return <>{replies.map((reply, i) => <button className="dbtn" key={`${i}:${reply}`} onClick={() => send(reply)}>{reply}</button>)}</>;
});
function Thought({ value, onToggle }: { value: WorkThought; onToggle(open: boolean): void }) {
  const box = useArrival<HTMLDivElement>(value.live), ended = useRef<HTMLDivElement>(null);
  const [folded, setFolded] = useState(false);
  // A thought that just ended is laid out open once, then folds, so the fold animates.
  useLayoutEffect(() => {
    if (!value.folding) { setFolded(false); return; }
    if (ended.current) ended.current.scrollTop = ended.current.scrollHeight;
    void box.current?.offsetHeight;
    setFolded(true);
  }, [value.folding]);
  const open = value.open && !(value.folding && folded);
  const text = value.live || value.folding ? liveText(value.text) : value.text;
  return <div ref={box} className={`dthink dstep${value.live ? " live" : ""}${open ? " open" : ""}`} data-folding={value.folding ? "" : undefined}><button data-thought={value.key} data-reveal="" aria-expanded={open} onClick={() => onToggle(!open)}><span className="lb">{thoughtLabel(value.ms)}</span><span className="cv" dangerouslySetInnerHTML={{ __html: ICON.chev }} /></button><div className="bd"><div>{value.live || value.folding ? <div className="tx"><div ref={ended} className={`kk${value.folding ? " ended" : ""}`} data-kk={value.live ? value.key : undefined}>{text}</div></div> : <div className="tx md">{text.split("\n").map((line, index) => <Fragment key={index}>{index > 0 && <br />}{line}</Fragment>)}</div>}</div></div></div>;
}
