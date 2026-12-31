import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { usePinchZoom } from "./pinch-zoom.ts";
import { commandKey } from "../ui/platform.ts";
import { hostOf } from "../settings/apps.ts";
import { hintModel } from "../bar/hints.ts";
import { HintView } from "../bar/hints-view.tsx";
import { invoke } from "../ui/tauri.ts";
import { COPY_ICON, ICON, Icon } from "../ui/icons.tsx";
import { closeViewer, drawViewer, fileKind, fileSize, GONE_PIC, loadPic, V, viewerAct, viewerKeys, type ViewerPic } from "./media.ts";
import { useDialogRef } from "../ui/parts.ts";
import { EMPTY_HIGHLIGHTS, type HighlightHistory } from "./image-edits-state.ts";
import type { ModelCanvasConstraint } from "./image-edits-state.ts";
import { ImageEditBar, ImageHighlightOverlay, IterationsStrip, nextVersionBadge, useLiveIterations, type EditFlightState } from "./image-edit-view.tsx";

export function ViewerImage({ picture }: { picture: ViewerPic }) {
  const file = picture.file;
  const [url, setUrl] = useState<string | null>(file ? null : picture.url);
  const [gone, setGone] = useState(false);
  useEffect(() => {
    if (!file) return;
    let active = true;
    void loadPic(file.id, file.mime).then(value => { if (active) { if (value) setUrl(value); else setGone(true); } });
    return () => { active = false; };
  }, [file?.id, file?.mime]);
  const zoom = usePinchZoom();
  return gone ? <div className="dmuted dcenter dfill">{GONE_PIC}</div> : <img ref={zoom} alt={picture.caption ?? ""} src={url ?? undefined} onError={() => setGone(true)} />;
}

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
  const close = useRef<HTMLButtonElement>(null);
  const stage = useRef<HTMLDivElement>(null);

  useEffect(() => { setEditing(initialEditing); }, [initialEditing]);
  useEffect(() => {
    setComparing(false);
    setHighlights(EMPTY_HIGHLIGHTS);
    setFocusedRegionId(null);
    V.pics = [...pictures];
    V.at = at;
  }, [at, live.activeIteration?.key]);
  useLayoutEffect(() => { if (!editing) close.current?.focus(); }, [at]);

  const shownPic = comparing && live.compareIteration ? live.compareIteration.viewerPic : picture;
  const name = pictureName(picture);
  const versionPart = live.activeIteration && hasIterations
    ? `${live.activeIteration.badge} (${at + 1} of ${pictures.length})`
    : (many ? `${at + 1} of ${pictures.length}` : "");
  const about = [versionPart, picture.file ? [fileKind(picture.file), picture.file.size ? fileSize(picture.file.size) : ""].filter(Boolean).join(", ") : ""].filter(Boolean).join(" · ");
  const keeps = !!picture.file || !!picture.saves, dialog = useDialogRef();
  const keys: [string, string][] = [...(many ? [["← →", "move"] as [string, string]] : []), ...(keeps ? [["⌘S", "save"] as [string, string], ["⌘C", "copy"] as [string, string]] : []), ["esc", "close"]];

  return <div ref={dialog} className="dover dviewer" id="viewer" role="dialog" aria-modal="true" aria-label={name} onKeyDown={event => {
    event.stopPropagation();
    if (event.key === "Tab") {
      const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")], index = buttons.indexOf(document.activeElement as HTMLButtonElement);
      event.preventDefault(); buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus();
    } else if (!editing) {
      if (event.key === "ArrowLeft" && at > 0) { event.preventDefault(); live.selectIndex(at - 1); }
      else if (event.key === "ArrowRight" && at < pictures.length - 1) { event.preventDefault(); live.selectIndex(at + 1); }
      else viewerKeys(event.nativeEvent, commandKey(event.nativeEvent));
    }
  }}>
    <div className="vt">
      <span className="tt"><b>{name}</b><small>{about}</small></span>
      <button type="button" className="cc-beside-act" data-v="edit" aria-label="Edit picture" title="Edit picture" aria-pressed={editing} onClick={() => { setComparing(false); setEditing(on => !on); }}><Icon name="highlight" size={14} /></button>
      {keeps ? <>
        <button type="button" className="cc-beside-act" data-v="copy" aria-label="Copy picture" title="Copy (⌘C)" onClick={() => viewerAct("copy")} dangerouslySetInnerHTML={{ __html: COPY_ICON }} />
        <button type="button" className="cc-beside-act" data-v="save" aria-label="Save to Downloads" title="Save (⌘S)" onClick={() => viewerAct("save")} dangerouslySetInnerHTML={{ __html: ICON.save }} />
      </> : !picture.url.startsWith("data:") && <button type="button" className="cc-beside-act" data-v="open" aria-label="Open in browser" title="Open in browser" onClick={() => viewerAct("open")}><Icon name="globe" size={14} /></button>}
      <button ref={close} type="button" className="cc-beside-act" data-v="close" aria-label="Close" title="Close (Esc)" onClick={() => viewerAct("close")} dangerouslySetInnerHTML={{ __html: ICON.x }} />
    </div>
    <div ref={stage} className="vi">
      {many && !editing && <button className="nav prev" data-v="prev" aria-label="Previous" disabled={at === 0} onClick={() => live.selectIndex(at - 1)} dangerouslySetInnerHTML={{ __html: ICON.chev }} />}
      <ViewerImage key={comparing && live.compareIteration ? `cmp:${live.compareIteration.key}` : `${at}:${live.activeIteration?.key ?? ""}`} picture={shownPic} />
      {comparing && live.compareIteration && <span className="cc-cmp-pill" role="status">{`Comparing: ${live.compareIteration.badge}`}</span>}
      {many && !editing && <button className="nav" data-v="next" aria-label="Next" disabled={at === pictures.length - 1} onClick={() => live.selectIndex(at + 1)} dangerouslySetInnerHTML={{ __html: ICON.chev }} />}
      {editing && <ImageHighlightOverlay container={stage} history={highlights} setHistory={setHighlights} onFocusRegion={setFocusedRegionId} modelConstraint={modelConstraint} flight={flight} onClose={() => setEditing(false)} />}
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
