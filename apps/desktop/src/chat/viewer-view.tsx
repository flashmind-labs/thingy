import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { clearStageZoomFocus, usePinchZoom } from "./pinch-zoom.ts";
import { commandKey } from "../ui/platform.ts";
import { hostOf } from "../settings/apps.ts";
import { hintModel } from "../bar/hints.ts";
import { HintView } from "../bar/hints-view.tsx";
import { invoke } from "../ui/tauri.ts";
import { COPY_ICON, ICON, Icon } from "../ui/icons.tsx";
import { closeViewer, drawViewer, fileKind, fileSize, GONE_PIC, isPicGone, loadPic, loadPicThumb, pictures, pictureThumbs, savePicturesZip, V, viewerAct, viewerKeys, type ViewerPic } from "./media.ts";
import { useDialogRef } from "../ui/parts.ts";
import { EMPTY_HIGHLIGHTS, type HighlightHistory } from "./image-edits-state.ts";
import type { ModelCanvasConstraint } from "./image-edits-state.ts";
import {
  CompareSplitIcon, ImageEditBar, ImageHighlightOverlay, IterationsStrip,
  nextVersionBadge, useLiveIterations, type EditFlightState,
} from "./image-edit-view.tsx";
import { ImagePeekLayer, ImageWipeCurtain, useHoldToPeek } from "./image-wipe-curtain.tsx";

export const ViewerImage = memo(function ViewerImage({
  picture,
  preferFull = false,
  onLoadingFullChange,
}: {
  picture: ViewerPic;
  preferFull?: boolean;
  onLoadingFullChange?: (loading: boolean) => void;
}) {
  const file = picture.file;
  const cachedFull = file ? pictures.get(file.id) : undefined;
  const cachedThumb = file ? pictureThumbs.get(file.id) : undefined;
  const [fullUrl, setFullUrl] = useState<string | null>(() => (
    file ? (typeof cachedFull === "string" ? cachedFull : null) : picture.url
  ));
  const [previewUrl, setPreviewUrl] = useState<string | null>(() => (
    file && typeof cachedThumb === "string" ? cachedThumb : null
  ));
  const [gone, setGone] = useState(false);

  useEffect(() => {
    if (!file) {
      setFullUrl(picture.url);
      setPreviewUrl(null);
      setGone(false);
      return;
    }

    let active = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;
    const hitFull = pictures.get(file.id);
    if (typeof hitFull === "string") {
      setFullUrl(hitFull);
      setGone(false);
      return;
    }

    setFullUrl(null);
    setGone(false);
    const hitThumb = pictureThumbs.get(file.id);
    if (typeof hitThumb === "string") {
      setPreviewUrl(hitThumb);
    } else {
      setPreviewUrl(null);
      if (!preferFull) {
        void loadPicThumb(file.id, file.mime).then(thumb => {
          if (active && thumb) setPreviewUrl(thumb);
        });
      }
    }

    const attempt = (retriesLeft: number) => {
      void loadPic(file.id, file.mime).then(value => {
        if (!active) return;
        if (value) {
          setFullUrl(value);
          setGone(false);
        } else if (isPicGone(file.id)) {
          setGone(true);
        } else if (retriesLeft > 0) {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1500);
        } else if (typeof pictureThumbs.get(file.id) !== "string") {
          setGone(true);
        }
      });
    };

    attempt(3);
    return () => {
      active = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [file?.id, file?.mime, file ? "" : picture.url]);

  const zoom = usePinchZoom();
  const displayUrl = fullUrl ?? previewUrl;
  const isPreview = fullUrl === null && previewUrl !== null;
  const loadingFull = Boolean(file && fullUrl === null && !gone);

  useLayoutEffect(() => {
    onLoadingFullChange?.(loadingFull);
  }, [loadingFull, onLoadingFullChange]);

  return gone
    ? <div className="dmuted dcenter dfill">{GONE_PIC}</div>
    : <img
        ref={zoom}
        alt={picture.caption ?? ""}
        src={displayUrl ?? undefined}
        decoding="async"
        data-preview={isPreview ? "" : undefined}
        onError={() => { if (!isPreview) setGone(true); }}
      />;
});

/// What a picture is called: its file's name, or the site it is on.
export const pictureName = (picture: ViewerPic) => picture.file ? picture.file.name : picture.name || hostOf(picture.url);

export function Viewer({
  pictures: initialPictures,
  at: initialAt,
  initialEditing = false,
  rootKey = null,
}: {
  pictures: ViewerPic[];
  at: number;
  initialEditing?: boolean;
  rootKey?: string | null;
}) {
  const live = useLiveIterations(initialPictures, initialAt, rootKey, next => { V.at = next; drawViewer(); });
  const { pictures, at } = live;
  const picture = pictures[at] ?? initialPictures[0], many = pictures.length > 1;
  const hasIterations = live.group !== null && live.group.iterations.length > 1;
  const [editing, setEditing] = useState(initialEditing);
  const [comparing, setComparing] = useState(false);
  const [highlights, setHighlights] = useState<HighlightHistory>(EMPTY_HIGHLIGHTS);
  const [focusedRegionId, setFocusedRegionId] = useState<string | null>(null);
  const [modelConstraint, setModelConstraint] = useState<ModelCanvasConstraint | null>(null);
  const [flight, setFlight] = useState<EditFlightState | null>(null);
  const [zipping, setZipping] = useState(false);
  const close = useRef<HTMLButtonElement>(null);
  const stage = useRef<HTMLDivElement>(null);

  useEffect(() => { setEditing(initialEditing); }, [initialEditing]);
  useEffect(() => {
    clearStageZoomFocus(stage.current);
    setComparing(false);
    setHighlights(EMPTY_HIGHLIGHTS);
    setFocusedRegionId(null);
    V.pics = [...pictures];
    V.at = at;
  }, [at, live.activeIteration?.key]);
  useLayoutEffect(() => { if (!editing) close.current?.focus(); }, [at]);

  const compareTarget = live.compareIteration;
  const compareFileId = compareTarget?.viewerPic.file?.id ?? null;
  const compareFileMime = compareTarget?.viewerPic.file?.mime ?? null;
  useEffect(() => {
    if (!compareFileId || !compareFileMime) return;
    void loadPic(compareFileId, compareFileMime);
  }, [compareFileId, compareFileMime]);
  const peeking = useHoldToPeek(flight === null && compareTarget !== null);
  const wipeActive = !editing && comparing && compareTarget !== null;
  const peekOnly = !wipeActive && peeking && compareTarget !== null;
  const name = pictureName(picture);
  const activeBadge = live.activeIteration?.badge ?? name;
  const versionPart = live.activeIteration && hasIterations
    ? `${live.activeIteration.badge} (${at + 1} of ${pictures.length})`
    : (many ? `${at + 1} of ${pictures.length}` : "");
  const about = [versionPart, picture.file ? [fileKind(picture.file), picture.file.size ? fileSize(picture.file.size) : ""].filter(Boolean).join(", ") : ""].filter(Boolean).join(" · ");
  const keeps = !!picture.file || !!picture.saves, dialog = useDialogRef();
  const keys: [string, string][] = [...(many ? [["← →", "move"] as [string, string]] : []), ...(keeps ? [["⌘S", "save"] as [string, string], ["⌘C", "copy"] as [string, string]] : []), ["esc", "close"]];

  return <div ref={dialog} className="dover dviewer" id="viewer" role="dialog" aria-modal="true" aria-label={name} onKeyDown={event => {
    event.stopPropagation();
    if (event.key === "Tab") {
      const buttons = [...event.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled), [role="slider"]')];
      const index = buttons.indexOf(document.activeElement as HTMLElement);
      event.preventDefault(); buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus();
    } else if (!editing) {
      if (event.key === "ArrowLeft" && at > 0) { event.preventDefault(); live.selectIndex(at - 1); }
      else if (event.key === "ArrowRight" && at < pictures.length - 1) { event.preventDefault(); live.selectIndex(at + 1); }
      else viewerKeys(event.nativeEvent, commandKey(event.nativeEvent));
    }
  }}>
    <div className="vt">
      <span className="tt"><b>{name}</b><small>{about}</small></span>
      {compareTarget && <button
        type="button"
        className="cc-beside-act"
        data-v="wipe"
        aria-label="Before and after wipe"
        title={comparing
          ? `Exit before/after wipe (${compareTarget.badge})`
          : `Before/after wipe with ${compareTarget.badge} (hold \\ to peek)`}
        aria-pressed={comparing}
        disabled={flight !== null}
        onClick={() => {
          const next = !comparing;
          if (next) setEditing(false);
          setComparing(next);
        }}
      ><CompareSplitIcon /></button>}
      <button type="button" className="cc-beside-act" data-v="edit" aria-label="Edit picture" title="Edit picture" aria-pressed={editing} onClick={() => { setComparing(false); setEditing(on => !on); }}><Icon name="highlight" size={14} /></button>
      {keeps ? <>
        <button type="button" className="cc-beside-act" data-v="copy" aria-label="Copy picture" title="Copy (⌘C)" onClick={() => viewerAct("copy")} dangerouslySetInnerHTML={{ __html: COPY_ICON }} />
        <button type="button" className="cc-beside-act" data-v="save" aria-label="Save to Downloads" title="Save (⌘S)" onClick={() => viewerAct("save")} dangerouslySetInnerHTML={{ __html: ICON.save }} />
      </> : !picture.url.startsWith("data:") && <button type="button" className="cc-beside-act" data-v="open" aria-label="Open in browser" title="Open in browser" onClick={() => viewerAct("open")}><Icon name="globe" size={14} /></button>}
      {pictures.length >= 2 && !hasIterations && <button
        type="button"
        className="cc-beside-act"
        data-v="zip"
        aria-label="Download ZIP"
        title="Download all photos as ZIP"
        disabled={zipping}
        onClick={() => {
          setZipping(true);
          void savePicturesZip(pictures).finally(() => setZipping(false));
        }}
      >ZIP</button>}
      <button ref={close} type="button" className="cc-beside-act" data-v="close" aria-label="Close" title="Close (Esc)" onClick={() => viewerAct("close")} dangerouslySetInnerHTML={{ __html: ICON.x }} />
    </div>
    <div ref={stage} className={`vi${wipeActive || peekOnly ? " wipe" : ""}`}>
      {many && !editing && <button className="nav prev" data-v="prev" aria-label="Previous" disabled={at === 0} onClick={() => live.selectIndex(at - 1)} dangerouslySetInnerHTML={{ __html: ICON.chev }} />}
      <div className="cc-wipe-slot">
        {wipeActive && compareTarget ? <ImageWipeCurtain
          beforePic={compareTarget.viewerPic}
          afterPic={picture}
          beforeKey={`before:${compareTarget.key}`}
          afterKey={`after:${at}:${live.activeIteration?.key ?? ""}`}
          beforeBadge={compareTarget.badge}
          afterBadge={activeBadge}
          peeking={peeking}
        /> : <>
          <ViewerImage key={`${at}:${live.activeIteration?.key ?? ""}`} picture={picture} />
          {peekOnly && compareTarget && <ImagePeekLayer
            beforePic={compareTarget.viewerPic}
            beforeKey={`peek:${compareTarget.key}`}
            beforeBadge={compareTarget.badge}
          />}
        </>}
      </div>
      {many && !editing && <button className="nav" data-v="next" aria-label="Next" disabled={at === pictures.length - 1} onClick={() => live.selectIndex(at + 1)} dangerouslySetInnerHTML={{ __html: ICON.chev }} />}
      {editing && !peekOnly && <ImageHighlightOverlay container={stage} history={highlights} setHistory={setHighlights} onFocusRegion={setFocusedRegionId} modelConstraint={modelConstraint} flight={flight} onClose={() => setEditing(false)} />}
    </div>
    {editing && <ImageEditBar
      container={stage}
      picture={picture}
      iteration={live.activeIteration}
      nextBadge={nextVersionBadge(live.group)}
      history={highlights}
      setHistory={setHighlights}
      focusedRegionId={focusedRegionId}
      onModelConstraintChange={setModelConstraint}
      onFlightChange={setFlight}
      onSent={() => closeViewer()}
    />}
    {!hasIterations && <div className="cap">{picture.caption}</div>}
    {hasIterations && live.group && <IterationsStrip
      group={live.group}
      at={at}
      comparing={comparing}
      setComparing={on => { if (on) setEditing(false); setComparing(on); }}
      compareTarget={live.compareIteration}
      flight={flight}
      onSelect={index => live.selectIndex(index)}
    />}
    <HintView value={hintModel(keys)} />
  </div>;
}

export function ViewerNotice({ text, path, bad }: { text: string; path: string | null; bad: boolean }) {
  return <div className={`dsaved${bad ? " bad" : ""}`} id="saved" role="status"><span>{text}</span>{path && <button className="dbtn" onClick={() => void invoke("reveal_file", { path }).catch(() => {})}>Show in Finder</button>}</div>;
}
