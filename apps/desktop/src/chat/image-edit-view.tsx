// Image iteration strip, before/after comparison, color-box point-to-correct,
// brush highlighting, model picker, and pixel-lock edit bar.
import {
  useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore,
  type DragEvent, type KeyboardEvent, type MouseEvent as ReactMouseEvent, type PointerEvent, type RefObject,
} from "react";
import { useStore } from "zustand";
import { changeListeners, current, S, type View } from "../bar/core.ts";
import type { OwnerModelChoices, ProviderAuthStatus, ServerKeysStatus } from "../settings/models-state.ts";
import { pushLayer } from "../ui/escape.ts";
import { Icon } from "../ui/icons.tsx";
import { openMenu, type MenuItem } from "../ui/menu.ts";
import { commandKey, MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { fitSize, type Rect } from "./annotate-state.ts";
import {
  MAX_PIC_CHARS, MAX_TOTAL_PIC_CHARS, PIC_SIDE, TOTAL_PICS_LIMIT_ERROR,
  attachError, attachPicture, attached, canvasJpeg, drawAttached, readStudioImageFiles, shrinkSource, unattach, unattachPictureUrl,
} from "./attach.ts";
import { body } from "./chat.ts";
import { touch } from "./chats.ts";
import { chatAsk } from "./chat-shell.tsx";
import { openSession, refreshSession } from "./history.ts";
import {
  DEFAULT_EXPAND_PROMPT, EDIT_RESOLUTIONS, type EditResolution, EMPTY_HIGHLIGHTS, EMPTY_STUDIO_EDITS, HIGHLIGHT_SIZES,
  MAX_COMPARE_MODELS, MAX_EDIT_BOXES, REGION_COLORS, RESIZE_DIRS,
  addColorRegion, addHighlightMark, analyzeIterations, appendSessionStudioEdits, availableEditModels,
  brushOutline, canRetryIteration, clampHistoryToCropLimit, clampMovedUnitPosition,
  clampNewUnitBox, clampResizedUnitBox, clampUnit, clearHighlights,
  clearImageStudioPendingRetry, clearStudioFlightOutcome, closeImageStudio, collectEditBoxes,
  computeExpandPaddingForPreset, computeModelCanvasConstraint, computeModelInputFrame, createClampedPointRegion,
  cycleRegionColor, distinctBrushColors, expandImageStudio,
  findIterationByKey, findIterationForPic, finishStudioFlight, formatImageUsage, getSessionStudioEdits, guideAttachmentPlace,
  hasAnyAnnotations, hasExpandPadding, imageContainBox, imageStudio, minimizeImageStudio,
  nextRegionColor, openImageStudio, parseGeneratedMeta,
  prepareDirectImageEdit, prepareIterationRetry, promoteImageStudioTargetFile, promoteImageStudioToFile,
  rebindImageStudioChatSession, recordHighlightSnapshot, redoHighlight, registerStudioFlight,
  removeBrushColor, removeColorRegion, removeStudioFlight, replaceImageStudioPictures,
  resolveEditModelOption, selectImageStudioAlbumSlot, setImageStudioCompanion, shortModelLabel, siblingIterationsFor,
  snapshotOf, studioEditToPictureEntry, studioFlights, studioImageEdits, summarizeEditPrompt, swapImageStudioCompanion, trimMarksWithEraser,
  undoHighlight, updateBrushNote, updateColorRegion, userPictureKey,
  type ActiveStudioFlight, type ChatPictureEntry, type ColorRegion, type EditImageReplyInfo, type EditMarkTool,
  type EditScope, type ExpandPadding1000, type HighlightHistory, type HighlightMark, type HighlightPoint,
  type HighlightSnapshot, type ImageEditFailureInfo,
  type ImageIteration, type ImageStudioSession, type IterationAnalysis,
  type IterationGroup, type ModelCanvasConstraint, type RegionColor,
  type ResizeDir, type RetryColorBox, type StudioAlbumState, type StudioCompanion,
  type StudioImageEditRecord,
} from "./image-edits-state.ts";
import { ImageExpandOverlay } from "./image-expand-overlay.tsx";
import {
  branchParentBadge, canHideVersion, iterationPrefs, reconstructIterationDraft,
  unhideGroupVersions, useIterationPrefs, visibleGroupIterations,
} from "./image-lineage.ts";
import {
  clampLassoDrawPoint, collectEditPolygons, createLassoRegion, isLassoRegion,
  lassoBounds, lassoClipPath, moveLassoRegion, paintLassoRegion, pointInLasso,
  type LassoPoint,
} from "./image-lasso.ts";
import {
  MultiModelCompareGrid,
  resolveMultiCompareItems,
  type MultiBatchEntry,
} from "./image-multi-compare.tsx";
import {
  copyPic, copyUrl, fileKind, fileSize, isPicGone, loadPic, loadPicThumb, openViewer,
  savePic, savePicturesZip, saveUrl, type PicFile, type PicRef, type SentImage, type ViewerPic,
} from "./media.ts";
import { mentionsIn, pickPictureMention } from "./mentions.tsx";
import { chatModels, ensureChatModelsLoaded } from "./model.ts";
import { ModelPicker } from "./model-picker.tsx";
import { closePanel, openPanel, panelKind } from "./panel.ts";
import { setAsk } from "./queue.ts";
import { peekTranscriptStore, type TurnView } from "./transcript.ts";
import { turnState } from "./turn-state.ts";
import { ImagePeekLayer, ImageWipeCurtain, useHoldToPeek } from "./image-wipe-curtain.tsx";
import { pictureName, ViewerImage } from "./viewer-view.tsx";
import { buildQuickActionEdit, ImageQuickActions, type ImageQuickAction } from "./image-quick-actions.tsx";

const EMPTY_TURNS: readonly TurnView[] = [];
const MIN_DRAG_UNIT = 0.025;
const MIN_RESIZE_UNIT = 0.05;

/// Data URLs of temporary color-marked guide copies sent during this session,
/// hidden from chat bubbles immediately while a turn is still running.
const sentGuideUrls = new Set<string>();

export function isTransientGuidePicture(
  image: PicRef,
  turnIndex: number,
  place: number,
  guideKeys: ReadonlySet<string>,
  turnPromptText: string,
): boolean {
  if ("url" in image && sentGuideUrls.has(image.url)) return true;
  const fileId = "id" in image ? image.id : null;
  if (guideKeys.has(userPictureKey(fileId, turnIndex, place))) return true;
  return place === guideAttachmentPlace(turnPromptText);
}

// ---------- Connected model options cache ----------

const RECENT_MODELS = "thingy.imageEdits.recent";

function recentModels(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT_MODELS) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === "string").slice(0, 20) : [];
  } catch { return []; }
}

function rememberModel(model: string | null) {
  if (!model) return;
  const ids = [model, ...recentModels().filter(id => id !== model)].slice(0, 20);
  try { localStorage.setItem(RECENT_MODELS, JSON.stringify(ids)); } catch { /* Storage is optional. */ }
}

let fetchingModels: Promise<void> | null = null;

function ensureEditCatalogLoaded(): Promise<void> {
  ensureChatModelsLoaded();
  const state = chatModels.getState();
  if (state.providerAuth !== null || state.serverKeys !== null || state.mediaModels.length > 0) {
    return Promise.resolve();
  }
  if (fetchingModels) return fetchingModels;

  fetchingModels = Promise.all([
    invoke<ProviderAuthStatus | null>("provider_auth").catch(() => null),
    invoke<ServerKeysStatus | null>("server_keys").catch(() => null),
    invoke<OwnerModelChoices | null>("owner_model_choices").catch(() => null),
  ]).then(([auth, keys, listed]) => {
    fetchingModels = null;
    chatModels.setState(prev => ({
      providerAuth: auth ?? prev.providerAuth,
      serverKeys: keys ?? prev.serverKeys,
      choices: listed ? listed.models : prev.choices,
      mediaPrices: listed ? (listed.media_prices ?? []) : prev.mediaPrices,
      mediaModels: listed ? (listed.media_models ?? []) : prev.mediaModels,
    }));
  });

  return fetchingModels;
}

export function useImageEditModels() {
  const providerAuth = useStore(chatModels, state => state.providerAuth);
  const serverKeys = useStore(chatModels, state => state.serverKeys);
  const mediaModels = useStore(chatModels, state => state.mediaModels);
  const [probed, setProbed] = useState(() => (
    providerAuth !== null || serverKeys !== null || mediaModels.length > 0
  ));

  useEffect(() => {
    let active = true;
    void ensureEditCatalogLoaded().then(() => {
      if (active) setProbed(true);
    });
    return () => { active = false; };
  }, []);

  const models = useMemo(() => {
    if (!probed && providerAuth === null && serverKeys === null && mediaModels.length === 0) {
      return [];
    }
    const openrouter = providerAuth
      ? providerAuth.openrouter_connected && providerAuth.openrouter_images !== false
      : null;
    const imagesOff = new Set<string>(providerAuth?.images_off ?? []);
    const configured = serverKeys
      ? new Set<string>(
          serverKeys.keys
            .filter(entry => entry.configured && !imagesOff.has(entry.service))
            .map(entry => entry.service),
        )
      : null;
    return availableEditModels(openrouter, configured, mediaModels);
  }, [probed, providerAuth, serverKeys, mediaModels]);

  const recent = useMemo(() => {
    const saved = recentModels();
    return saved.find(id => models.some(item => item.id === id)) ?? null;
  }, [models]);
  return { models, recent };
}

// ---------- Transcript extraction ----------

/// Extracts chronological user, `image_gen`, and silent Photo Studio pictures from `turns` and `studioEdits`.
export function entriesFromTurns(
  turns: readonly TurnView[],
  studioEdits: readonly StudioImageEditRecord[] = EMPTY_STUDIO_EDITS,
): ChatPictureEntry[] {
  const entries: ChatPictureEntry[] = [];

  for (let turnIndex = 0; turnIndex < turns.length; turnIndex++) {
    const view = turns[turnIndex];
    const prompt = turnState(view.turn).question ?? "";
    const guidePlace = guideAttachmentPlace(prompt);

    if (view.pictures) {
      for (let i = 0; i < view.pictures.length; i++) {
        const pic = view.pictures[i];
        const isGuide = ("url" in pic && sentGuideUrls.has(pic.url)) || i + 1 === guidePlace;
        if ("id" in pic) {
          entries.push({
            kind: "user",
            fileId: pic.id,
            url: null,
            mime: pic.mime,
            place: i + 1,
            turnIndex,
            prompt,
            isGuideAttachment: isGuide,
          });
        } else {
          const dataMime = /^data:(image\/[a-z0-9.+-]+);base64,/i.exec(pic.url)?.[1] ?? "image/jpeg";
          entries.push({
            kind: "user",
            fileId: null,
            url: pic.url,
            mime: dataMime,
            place: i + 1,
            turnIndex,
            prompt,
            isGuideAttachment: isGuide,
          });
        }
      }
    }

    if (view.sent?.pictures) {
      for (const pic of view.sent.pictures) {
        if (!pic.file) continue;
        const meta = parseGeneratedMeta(pic.generated);
        if (!meta) continue;
        entries.push({
          kind: "generated",
          file: pic.file,
          caption: pic.caption,
          turnIndex,
          prompt: meta.prompt,
          costUsd: meta.costUsd,
          inputTokens: meta.inputTokens,
          outputTokens: meta.outputTokens,
          totalTokens: meta.totalTokens,
          model: meta.model,
          lockedPixels: meta.lockedPixels,
          cropEdit: meta.cropEdit,
          size: meta.size,
          editBoxes: meta.editBoxes,
          editPolygons: meta.editPolygons,
          expandPadding: meta.expandPadding,
          sources: meta.sources,
          sourceFiles: meta.sourceFiles,
        });
      }
    }
  }

  for (let i = 0; i < studioEdits.length; i++) {
    const entry = studioEditToPictureEntry(studioEdits[i], turns.length + i);
    if (entry) entries.push(entry);
  }

  return entries;
}

const EMPTY_ANALYSIS: IterationAnalysis = { groups: [], guideKeys: new Set<string>() };

let cachedTurnsRef: readonly TurnView[] | null = null;
let cachedStudioEditsRef: readonly StudioImageEditRecord[] = EMPTY_STUDIO_EDITS;
let cachedAnalysis: IterationAnalysis | null = null;

function activeStudioSessionId(): string | null {
  return imageStudio.getState().session?.chatSession ?? S.session;
}

function turnsHaveSamePictureInputs(
  prev: readonly TurnView[],
  next: readonly TurnView[],
): boolean {
  if (prev.length !== next.length) return false;

  for (let i = 0; i < next.length; i++) {
    const a = prev[i];
    const b = next[i];
    if (a === b) continue;
    if (a.pictures !== b.pictures) return false;
    if ((a.sent?.pictures ?? null) !== (b.sent?.pictures ?? null)) return false;
    if (b.pictures && b.pictures.length > 0) {
      if ((turnState(a.turn).question ?? "") !== (turnState(b.turn).question ?? "")) {
        return false;
      }
    }
  }

  return true;
}

/// Memoized iteration analysis shared across chat picture components and imperative lookups.
export function analysisForTurns(
  turns: readonly TurnView[],
  studioEdits: readonly StudioImageEditRecord[] = getSessionStudioEdits(activeStudioSessionId()),
): IterationAnalysis {
  if (turns.length === 0 && studioEdits.length === 0) return EMPTY_ANALYSIS;
  if (turns === cachedTurnsRef && studioEdits === cachedStudioEditsRef && cachedAnalysis !== null) {
    return cachedAnalysis;
  }
  if (
    cachedTurnsRef !== null
    && cachedAnalysis !== null
    && studioEdits === cachedStudioEditsRef
    && turnsHaveSamePictureInputs(cachedTurnsRef, turns)
  ) {
    cachedTurnsRef = turns;
    return cachedAnalysis;
  }

  const analysis = analyzeIterations(entriesFromTurns(turns, studioEdits));
  cachedTurnsRef = turns;
  cachedStudioEditsRef = studioEdits;
  cachedAnalysis = analysis;
  return analysis;
}

/// Snapshot of the active chat's image iteration groups.
export function currentIterationGroups(): readonly IterationGroup[] {
  const store = peekTranscriptStore(body());
  const turns = store ? store.getState().turns : EMPTY_TURNS;
  return analysisForTurns(turns).groups;
}

/// Kept pictures in the active chat for the `@` menu, newest first.
export function chatPictureMentionItems(): { id: string; name: string; note: string }[] {
  const groups = currentIterationGroups();
  const seen = new Set<string>();
  const items: { id: string; name: string; note: string }[] = [];

  for (let g = groups.length - 1; g >= 0; g--) {
    const { iterations } = groups[g];
    for (let i = iterations.length - 1; i >= 0; i--) {
      const it = iterations[i];
      if (!it.fileId || seen.has(it.fileId)) continue;
      seen.add(it.fileId);
      const label = it.viewerPic.file?.name ?? it.name;
      const note = iterations.length > 1
        ? `${it.badge} of ${iterations.length}${it.prompt ? ` · ${it.prompt}` : ""}`
        : (it.prompt || "Picture in this chat");
      items.push({ id: it.fileId, name: label, note });
    }
  }

  return items;
}

/// Opens a kept picture from the active chat by `fileId`, loading its iteration history in Image Studio on desktop.
export function openChatPicture(fileId: string, editing = false): void {
  const groups = currentIterationGroups();
  const hit = findIterationByKey(groups, `file:${fileId}`);
  if (hit) {
    const pics = hit.group.iterations.map(item => item.viewerPic);
    if (openImageStudio({ pictures: pics, at: hit.index, rootKey: hit.group.rootKey, chatSession: S.session })) {
      if (panelKind.getState().kind === "pictures") closePanel();
      return;
    }
    openViewer(pics, hit.index, { editing, rootKey: hit.group.rootKey });
    return;
  }

  const store = peekTranscriptStore(body());
  if (!store) return;

  for (const view of store.getState().turns) {
    for (const pic of view.sent?.pictures ?? []) {
      if (pic.file?.id === fileId) {
        if (openImageStudio({ pictures: [pic], at: 0, chatSession: S.session })) {
          if (panelKind.getState().kind === "pictures") closePanel();
          return;
        }
        openViewer([pic], 0, { editing });
        return;
      }
    }
  }
}

/// Opens a kept picture from the active chat by `fileId`, loading its iteration history in Image Studio on desktop
/// and immediately opening the model picker to retry that version with another model.
export function openChatPictureForRetry(fileId: string): void {
  const groups = currentIterationGroups();
  const hit = findIterationByKey(groups, `file:${fileId}`);
  if (!hit) {
    openChatPicture(fileId, true);
    return;
  }
  const target = hit.group.iterations[hit.index];
  const pics = hit.group.iterations.map(item => item.viewerPic);
  if (openImageStudio({
    pictures: pics,
    at: hit.index,
    rootKey: hit.group.rootKey,
    chatSession: S.session,
    pendingRetryKey: target ? target.key : null,
  })) {
    if (panelKind.getState().kind === "pictures") closePanel();
    return;
  }
  openViewer(pics, hit.index, { editing: true, rootKey: hit.group.rootKey });
}

/// Opens a kept picture explicitly in `#side-panel` (for right-click "Open in side panel").
export function openChatPictureInSidePanel(fileId: string): void {
  const groups = currentIterationGroups();
  const hit = findIterationByKey(groups, `file:${fileId}`);
  if (hit) {
    const pics = hit.group.iterations.map(item => item.viewerPic);
    if (openPanel({ kind: "pictures", pictures: pics, at: hit.index, editing: false, rootKey: hit.group.rootKey })) {
      closeImageStudio();
      return;
    }
    openViewer(pics, hit.index, { editing: false, rootKey: hit.group.rootKey });
    return;
  }

  const store = peekTranscriptStore(body());
  if (!store) return;

  for (const view of store.getState().turns) {
    for (const pic of view.sent?.pictures ?? []) {
      if (pic.file?.id === fileId) {
        if (openPanel({ kind: "pictures", pictures: [pic], at: 0, editing: false })) {
          closeImageStudio();
          return;
        }
        openViewer([pic], 0, { editing: false });
        return;
      }
    }
  }
}

/// Opens `pics[at]` in Image Studio on desktop, expanding to its full iteration chain when it belongs to one.
/// When `preferLatest` is true on a root image with newer edits, opens the newest version.
export function openPictureWithIterations(
  pics: readonly ViewerPic[],
  at: number,
  editing = false,
  preferLatest = false,
): void {
  const target = pics[at];
  if (!target) return;
  const groups = currentIterationGroups();
  const hit = findIterationForPic(groups, target);

  if (hit && hit.group.iterations.length > 1) {
    const latestVisible = visibleGroupIterations(hit.group, iterationPrefs.getState().hidden).visible.at(-1)?.index
      ?? (hit.group.iterations.length - 1);
    const targetIndex = (preferLatest || editing) && hit.index === 0
      ? latestVisible
      : hit.index;
    const chainPics = hit.group.iterations.map(item => item.viewerPic);
    if (openImageStudio({ pictures: chainPics, at: targetIndex, rootKey: hit.group.rootKey, chatSession: S.session })) {
      if (panelKind.getState().kind === "pictures") closePanel();
      return;
    }
    openViewer(chainPics, targetIndex, { editing, rootKey: hit.group.rootKey });
    return;
  }

  if (openImageStudio({ pictures: [...pics], at, rootKey: hit?.group.rootKey ?? null, chatSession: S.session })) {
    if (panelKind.getState().kind === "pictures") closePanel();
    return;
  }
  openViewer([...pics], at, { editing, rootKey: hit?.group.rootKey ?? null });
}

/// Opens `pics[at]` explicitly in `#side-panel` (for right-click "Open in side panel").
export function openPictureInSidePanel(
  pics: readonly ViewerPic[],
  at: number,
  preferLatest = false,
): void {
  const target = pics[at];
  if (!target) return;
  const groups = currentIterationGroups();
  const hit = findIterationForPic(groups, target);

  if (hit && hit.group.iterations.length > 1) {
    const targetIndex = preferLatest && hit.index === 0
      ? hit.group.iterations.length - 1
      : hit.index;
    const chainPics = hit.group.iterations.map(item => item.viewerPic);
    if (openPanel({ kind: "pictures", pictures: chainPics, at: targetIndex, editing: false, rootKey: hit.group.rootKey })) {
      closeImageStudio();
      return;
    }
    openViewer(chainPics, targetIndex, { editing: false, rootKey: hit.group.rootKey });
    return;
  }

  if (openPanel({ kind: "pictures", pictures: [...pics], at, editing: false, rootKey: hit?.group.rootKey ?? null })) {
    closeImageStudio();
    return;
  }
  openViewer([...pics], at, { editing: false, rootKey: hit?.group.rootKey ?? null });
}

export function sentImagesToViewerPics(images: readonly SentImage[]): ViewerPic[] {
  return images.map(image => (
    image.file
      ? { file: image.file, caption: image.caption }
      : { url: image.url, caption: image.caption }
  ));
}

export function resolveAlbumSlotTarget(
  groups: readonly IterationGroup[],
  items: readonly ViewerPic[],
  slotIndex: number,
  preferLatest = true,
): {
  readonly pictures: ViewerPic[];
  readonly at: number;
  readonly rootKey: string | null;
  readonly latestPic: ViewerPic;
  readonly badge: string | null;
} {
  const clamped = Math.min(Math.max(0, slotIndex), Math.max(0, items.length - 1));
  const item = items[clamped];
  if (!item) {
    return { pictures: [], at: 0, rootKey: null, latestPic: { url: "" }, badge: null };
  }
  const hit = findIterationForPic(groups, item);
  if (hit && hit.group.iterations.length > 0) {
    const visible = visibleGroupIterations(hit.group, iterationPrefs.getState().hidden).visible;
    const latestEntry = visible.at(-1) ?? {
      item: hit.group.iterations[hit.group.iterations.length - 1],
      index: hit.group.iterations.length - 1,
    };
    const at = preferLatest && hit.group.iterations.length > 1 ? latestEntry.index : hit.index;
    return {
      pictures: hit.group.iterations.map(it => it.viewerPic),
      at,
      rootKey: hit.group.rootKey,
      latestPic: latestEntry.item.viewerPic,
      badge: hit.group.iterations.length > 1 || latestEntry.item.model !== null ? latestEntry.item.badge : null,
    };
  }
  return {
    pictures: [item],
    at: 0,
    rootKey: null,
    latestPic: item,
    badge: null,
  };
}

/// Resolves every slot in `items` to its newest visible iteration for bulk `.zip` export.
export function latestAlbumViewerPics(
  groups: readonly IterationGroup[],
  items: readonly ViewerPic[],
): ViewerPic[] {
  return items.map((_, index) => resolveAlbumSlotTarget(groups, items, index, true).latestPic);
}

/// Opens photo `index` of a multi-photo turn album in Image Studio (preserving both album stepping
/// and that photo's own `Original -> v1` iteration chain) or in `Viewer` on mobile/quick bar.
export function openAlbumPicture(
  images: readonly SentImage[],
  index: number,
  editing = false,
): void {
  const albumItems = sentImagesToViewerPics(images);
  if (albumItems.length === 0) return;
  const clamped = Math.min(Math.max(0, index), albumItems.length - 1);
  const groups = currentIterationGroups();
  const target = resolveAlbumSlotTarget(groups, albumItems, clamped, true);

  if (openImageStudio({
    pictures: target.pictures,
    at: target.at,
    rootKey: target.rootKey,
    album: { items: albumItems, index: clamped },
    chatSession: S.session,
  })) {
    if (panelKind.getState().kind === "pictures") closePanel();
    return;
  }

  const latestPics = latestAlbumViewerPics(groups, albumItems);
  openViewer(latestPics, clamped, { editing, rootKey: null });
}

/// Reactive subscription to the open chat's turns for live iteration updates.
export function useOpenChatTurns(): readonly TurnView[] {
  const store = peekTranscriptStore(body());
  return useSyncExternalStore(
    onStoreChange => store ? store.subscribe(onStoreChange) : () => {},
    () => store ? store.getState().turns : EMPTY_TURNS,
    () => EMPTY_TURNS,
  );
}

export function useIterationAnalysis(): IterationAnalysis {
  const store = peekTranscriptStore(body());
  return useSyncExternalStore(
    onStoreChange => {
      const unsubTurns = store ? store.subscribe(onStoreChange) : () => {};
      const unsubEdits = studioImageEdits.subscribe(onStoreChange);
      const unsubStudio = imageStudio.subscribe((state, prev) => {
        if (state.session?.chatSession !== prev.session?.chatSession) onStoreChange();
      });
      return () => {
        unsubTurns();
        unsubEdits();
        unsubStudio();
      };
    },
    () => {
      const turns = store ? store.getState().turns : EMPTY_TURNS;
      return analysisForTurns(turns, getSessionStudioEdits(activeStudioSessionId()));
    },
    () => EMPTY_ANALYSIS,
  );
}

export function useIterationGroups(): readonly IterationGroup[] {
  return useIterationAnalysis().groups;
}

export interface LiveIterationView {
  pictures: readonly ViewerPic[];
  at: number;
  group: IterationGroup | null;
  activeIteration: ImageIteration | null;
  compareIteration: ImageIteration | null;
  selectIndex(index: number): void;
  selectFileId(fileId: string): void;
  markWaitingForNext(): void;
}

/// Keeps the viewer's picture list synchronized with live `image_gen` iterations.
export function useLiveIterations(
  initialPics: readonly ViewerPic[],
  initialAt: number,
  rootKey: string | null,
  onTurn?: (at: number) => void,
): LiveIterationView {
  const groups = useIterationGroups();
  const clampedInitialAt = Math.min(Math.max(0, initialAt), Math.max(0, initialPics.length - 1));
  const initialTarget = initialPics[clampedInitialAt] ?? initialPics[0];
  const targetIdentity = `${rootKey ?? ""}:${clampedInitialAt}:${initialTarget?.file?.id ?? initialTarget?.url ?? ""}`;

  const [selectedKey, setSelectedKey] = useState<string | null>(() => {
    if (!initialTarget) return null;
    if (initialTarget.file) return `file:${initialTarget.file.id}`;
    return null;
  });
  const [waitingNext, setWaitingNext] = useState(false);

  const prevTargetIdentity = useRef(targetIdentity);
  if (prevTargetIdentity.current !== targetIdentity) {
    prevTargetIdentity.current = targetIdentity;
    const nextKey = initialTarget?.file ? `file:${initialTarget.file.id}` : null;
    if (selectedKey !== nextKey) {
      setSelectedKey(nextKey);
    }
    if (waitingNext) {
      setWaitingNext(false);
    }
  }

  const isMultiAlbumList = useMemo(() => {
    if (rootKey !== null || initialPics.length < 2) return false;
    const firstRoot = initialTarget ? findIterationForPic(groups, initialTarget)?.group.rootKey ?? null : null;
    if (firstRoot === null) return true;
    return initialPics.some(pic => (findIterationForPic(groups, pic)?.group.rootKey ?? null) !== firstRoot);
  }, [groups, rootKey, initialPics, initialTarget]);

  const matchedGroup = useMemo(() => {
    if (isMultiAlbumList) return null;
    if (rootKey) {
      const byRoot = groups.find(g => g.rootKey === rootKey);
      if (byRoot) return byRoot;
    }

    if (selectedKey) {
      const bySelected = findIterationByKey(groups, selectedKey);
      if (bySelected) return bySelected.group;
    }

    if (!initialTarget) return null;
    return findIterationForPic(groups, initialTarget)?.group ?? null;
  }, [groups, isMultiAlbumList, rootKey, selectedKey, initialTarget]);

  const prevCount = useRef(matchedGroup?.iterations.length ?? 0);

  useEffect(() => {
    if (!matchedGroup || !initialTarget) return;
    const hit = findIterationForPic([matchedGroup], initialTarget);
    if (hit) setSelectedKey(matchedGroup.iterations[hit.index].key);
  }, [clampedInitialAt]);

  useEffect(() => {
    const len = matchedGroup?.iterations.length ?? 0;
    if (matchedGroup && len > prevCount.current && waitingNext) {
      const newest = matchedGroup.iterations[len - 1];
      setSelectedKey(newest.key);
      setWaitingNext(false);
    }

    prevCount.current = len;
  }, [matchedGroup, waitingNext]);

  const selectFileId = (fileId: string) => {
    setWaitingNext(false);
    setSelectedKey(`file:${fileId}`);
  };

  if (isMultiAlbumList) {
    const resolvedPics = latestAlbumViewerPics(groups, initialPics);
    const activePic = resolvedPics[clampedInitialAt] ?? initialTarget;
    const hit = activePic ? findIterationForPic(groups, activePic) : null;
    const active = hit ? (hit.group.iterations[hit.index] ?? null) : null;
    const parent = active && active.step > 0 && hit
      ? ((active.parentKey
        ? hit.group.iterations.find(it => it.key === active.parentKey)
        : null) ?? (hit.index > 0 ? hit.group.iterations[hit.index - 1] : null))
      : null;
    return {
      pictures: resolvedPics,
      at: clampedInitialAt,
      group: null,
      activeIteration: active,
      compareIteration: parent,
      selectIndex: next => onTurn?.(next),
      selectFileId,
      markWaitingForNext: () => setWaitingNext(true),
    };
  }

  if (matchedGroup && matchedGroup.iterations.length > 1) {
    const found = selectedKey ? matchedGroup.iterations.findIndex(it => it.key === selectedKey) : -1;
    const index = found >= 0 ? found : matchedGroup.iterations.length - 1;
    const active = matchedGroup.iterations[index] ?? matchedGroup.iterations[0];
    const parent = (active.parentKey
      ? matchedGroup.iterations.find(it => it.key === active.parentKey)
      : null) ?? (index > 0 ? matchedGroup.iterations[index - 1] : null);

    return {
      pictures: matchedGroup.iterations.map(it => it.viewerPic),
      at: index,
      group: matchedGroup,
      activeIteration: active,
      compareIteration: active.step > 0 ? (parent ?? matchedGroup.iterations[0]) : null,
      selectIndex: next => {
        const chosen = matchedGroup.iterations[next];
        if (chosen) {
          setWaitingNext(false);
          setSelectedKey(chosen.key);
        }
      },
      selectFileId,
      markWaitingForNext: () => setWaitingNext(true),
    };
  }

  const single = matchedGroup?.iterations[0] ?? null;
  return {
    pictures: initialPics,
    at: clampedInitialAt,
    group: matchedGroup,
    activeIteration: single,
    compareIteration: null,
    selectIndex: next => onTurn?.(next),
    selectFileId,
    markWaitingForNext: () => setWaitingNext(true),
  };
}

// ---------- Canvas rendering for `image 2` visual guide ----------

function paintRegionBox(
  cx: CanvasRenderingContext2D,
  box: { color: RegionColor; left: number; top: number; width: number; height: number },
  width: number,
  height: number,
): void {
  cx.save();
  const x = box.left * width;
  const y = box.top * height;
  const w = box.width * width;
  const h = box.height * height;
  cx.fillStyle = box.color.fill;
  cx.strokeStyle = box.color.stroke;
  cx.lineWidth = Math.max(3, Math.round(Math.max(width, height) * 0.005));
  cx.beginPath();
  cx.roundRect(x, y, w, h, 4);
  cx.fill();
  cx.stroke();
  cx.restore();
}

function paintMark(
  cx: CanvasRenderingContext2D,
  mark: HighlightMark,
  width: number,
  height: number,
): void {
  if (mark.kind === "box") {
    paintRegionBox(cx, mark, width, height);
    return;
  }

  cx.save();
  const pts = brushOutline(mark, width, height);
  if (pts.length >= 3) {
    cx.beginPath();
    cx.moveTo(pts[0][0], pts[0][1]);
    for (let i = 1; i < pts.length; i++) {
      const midX = (pts[i - 1][0] + pts[i][0]) / 2;
      const midY = (pts[i - 1][1] + pts[i][1]) / 2;
      cx.quadraticCurveTo(pts[i - 1][0], pts[i - 1][1], midX, midY);
    }

    cx.closePath();
    cx.fillStyle = mark.color.fill;
    cx.strokeStyle = mark.color.stroke;
    cx.lineWidth = Math.max(2, Math.max(width, height) * 0.0025);
    cx.fill();
    cx.stroke();
  }

  cx.restore();
}

function stageImageElement(container: HTMLElement | null): HTMLImageElement | null {
  if (!container) return null;
  return container.querySelector<HTMLImageElement>('[data-wipe-role="after"] img')
    ?? container.querySelector<HTMLImageElement>(".cc-studio-stage img, .cc-beside-picture img, .vi img, img");
}

/// Renders the colored-outline guide (`image 2`) without digits or UI handles on the pixels.
function renderGuideFromStage(
  container: HTMLElement | null,
  history: HighlightHistory,
): string | null {
  const img = stageImageElement(container);
  if (!img || !img.naturalWidth || !img.naturalHeight) return null;
  const out = fitSize(img.naturalWidth, img.naturalHeight, PIC_SIDE);
  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d");
  if (!cx) return null;

  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, out.width, out.height);

  try {
    cx.drawImage(img, 0, 0, out.width, out.height);
    for (const region of history.regions) {
      if (isLassoRegion(region)) paintLassoRegion(cx, region, out.width, out.height);
      else paintRegionBox(cx, region, out.width, out.height);
    }
    for (const mark of history.marks) paintMark(cx, mark, out.width, out.height);
    const guide = canvasJpeg(canvas, 0.9);
    return guide.length <= MAX_PIC_CHARS ? guide : null;
  } catch {
    return null;
  }
}

function loadImageElement(src: string): Promise<HTMLImageElement | null> {
  return new Promise(resolve => {
    const img = new Image();
    img.onload = () => resolve(img.naturalWidth > 0 && img.naturalHeight > 0 ? img : null);
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

function renderGuideBoxesOnImage(
  img: HTMLImageElement,
  boxes: readonly RetryColorBox[],
): string | null {
  if (!img.naturalWidth || !img.naturalHeight || boxes.length === 0) return null;
  const out = fitSize(img.naturalWidth, img.naturalHeight, PIC_SIDE);
  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d");
  if (!cx) return null;
  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, out.width, out.height);
  try {
    cx.drawImage(img, 0, 0, out.width, out.height);
    for (const box of boxes) paintRegionBox(cx, box, out.width, out.height);
    const guide = canvasJpeg(canvas, 0.9);
    return guide.length <= MAX_PIC_CHARS ? guide : null;
  } catch {
    return null;
  }
}

/// Encodes an external stage image within `PIC_SIDE` and `MAX_PIC_CHARS`.
function renderCleanPictureFromStage(container: HTMLElement | null): string | null {
  const img = stageImageElement(container);
  if (!img || !img.naturalWidth || !img.naturalHeight) return null;
  try {
    return shrinkSource(img, img.naturalWidth, img.naturalHeight, 0.9);
  } catch {
    return null;
  }
}

// ---------- In-flight progress state & elapsed timer ----------

export interface FlightChip {
  readonly key: string;
  readonly label: string;
  readonly colorStroke: string | null;
  readonly text: string;
}

export interface EditFlightState {
  readonly startedAt: number;
  readonly targetSession: string;
  readonly modelLabel: string;
  readonly scope: EditScope;
  readonly lockedBoxes: readonly { left: number; top: number; width: number; height: number }[];
  readonly lockedPolygons?: readonly (readonly LassoPoint[])[];
  readonly chips: readonly FlightChip[];
  readonly nextBadge: string;
  cancel(): void;
}

export function nextVersionBadge(group: IterationGroup | null): string {
  if (!group || group.iterations.length === 0) return "v1";
  const startsFromUser = group.iterations[0]?.badge === "Original";
  return startsFromUser ? `v${group.iterations.length}` : `v${group.iterations.length + 1}`;
}

function formatFlightSeconds(ms: number): string {
  const secs = Math.max(0, ms) / 1000;
  return `${secs < 10 ? "0" : ""}${secs.toFixed(1)}s`;
}

function useFlightElapsed(startedAt: number | null): string {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (startedAt === null) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 100);
    return () => clearInterval(timer);
  }, [startedAt]);
  return startedAt === null ? "00.0s" : formatFlightSeconds(now - startedAt);
}

// ---------- Interactive color-box & brush overlay ----------

let nextRegionSeq = 1;

export function ImageHighlightOverlay({
  container,
  history,
  setHistory,
  onFocusRegion,
  modelConstraint = null,
  flight = null,
  justCompleted = false,
  showIdleHint = true,
  handleEscape = true,
  onClose,
}: {
  container: RefObject<HTMLDivElement | null>;
  history: HighlightHistory;
  setHistory(next: HighlightHistory | ((prev: HighlightHistory) => HighlightHistory)): void;
  onFocusRegion?: (regionId: string) => void;
  modelConstraint?: ModelCanvasConstraint | null;
  flight?: EditFlightState | null;
  justCompleted?: boolean;
  showIdleHint?: boolean;
  handleEscape?: boolean;
  onClose(): void;
}) {
  const veilMaskId = useId();
  const elapsed = useFlightElapsed(flight?.startedAt ?? null);
  const inFlight = flight !== null;
  const layer = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const historyRef = useRef(history);
  historyRef.current = history;
  const [tool, setTool] = useState<EditMarkTool>("region");
  const [brushColor, setBrushColor] = useState<RegionColor>(REGION_COLORS[3]);
  const [sizeRatio, setSizeRatio] = useState<number>(HIGHLIGHT_SIZES[1].ratio);
  const [imgRect, setImgRect] = useState<Rect | null>(null);
  const [layerSize, setLayerSize] = useState<{ width: number; height: number } | null>(null);
  const [zoomPct, setZoomPct] = useState(100);
  const [draftMark, setDraftMark] = useState<HighlightMark | null>(null);
  const [draftBox, setDraftBox] = useState<{ color: RegionColor; left: number; top: number; width: number; height: number } | null>(null);
  const [draftLasso, setDraftLasso] = useState<{ color: RegionColor; points: readonly LassoPoint[] } | null>(null);

  const activeDrag = useRef<
    | { kind: "brush"; pointer: number; pressed: boolean; points: HighlightPoint[] }
    | { kind: "eraser"; pointer: number; lastPt: HighlightPoint; startSnapshot: HighlightSnapshot; erased: boolean }
    | { kind: "new-region"; pointer: number; color: RegionColor; start: readonly [number, number] }
    | { kind: "new-lasso"; pointer: number; color: RegionColor; points: LassoPoint[] }
    | { kind: "move-region"; pointer: number; id: string; startU: number; startV: number; origLeft: number; origTop: number; width: number; height: number; origPoints: readonly LassoPoint[] | null; startSnapshot: HighlightSnapshot; moved: boolean }
    | { kind: "resize-region"; pointer: number; id: string; dir: ResizeDir; orig: { left: number; top: number; width: number; height: number }; startSnapshot: HighlightSnapshot; moved: boolean }
    | null
  >(null);

  const anyMarks = hasAnyAnnotations(history);

  useEffect(() => {
    if (!handleEscape) return;
    return pushLayer(() => {
      if (flight) flight.cancel();
      else if (anyMarks) setHistory(clearHighlights);
      else onClose();
    });
  }, [anyMarks, flight, handleEscape, onClose, setHistory]);

  useEffect(() => {
    const host = container.current;
    const overlay = layer.current;
    if (!host || !overlay) return;

    let observedImg: HTMLImageElement | null = null;
    const ro = new ResizeObserver(() => measure());
    const syncObservedImg = (next: HTMLImageElement | null) => {
      if (next === observedImg) return;
      if (observedImg) ro.unobserve(observedImg);
      observedImg = next;
      if (observedImg) ro.observe(observedImg);
    };

    const measure = () => {
      const pct = Number(host.dataset.zoomPct || "100");
      setZoomPct(Number.isFinite(pct) && pct > 0 ? pct : 100);
      const img = stageImageElement(host);
      syncObservedImg(img);
      const layerBox = overlay.getBoundingClientRect();
      setLayerSize(
        layerBox.width > 0 && layerBox.height > 0
          ? { width: layerBox.width, height: layerBox.height }
          : null,
      );
      if (!img || !img.complete || !img.naturalWidth || !img.naturalHeight || layerBox.width <= 0 || layerBox.height <= 0) {
        setImgRect(null);
        return;
      }

      const box = img.getBoundingClientRect();
      const fitted = imageContainBox(box.width, box.height, img.naturalWidth, img.naturalHeight);
      if (!fitted) {
        setImgRect(null);
        return;
      }

      setImgRect({
        left: box.left - layerBox.left + fitted.left,
        top: box.top - layerBox.top + fitted.top,
        width: fitted.width,
        height: fitted.height,
      });
    };

    measure();
    ro.observe(overlay);
    host.addEventListener("load", measure, true);
    host.addEventListener("thingy:zoom", measure);

    const mo = new MutationObserver(measure);
    mo.observe(host, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });

    return () => {
      ro.disconnect();
      mo.disconnect();
      host.removeEventListener("load", measure, true);
      host.removeEventListener("thingy:zoom", measure);
    };
  }, [container]);

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !imgRect) return;
    const dpr = window.devicePixelRatio || 1;
    const maxSide = Math.max(1, imgRect.width, imgRect.height);
    const scale = Math.min(dpr, 4096 / maxSide);
    const w = Math.max(1, Math.round(imgRect.width * scale));
    const h = Math.max(1, Math.round(imgRect.height * scale));
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    const cx = canvas.getContext("2d");
    if (!cx) return;
    cx.setTransform(1, 0, 0, 1, 0, 0);
    cx.clearRect(0, 0, w, h);
    cx.setTransform(scale, 0, 0, scale, 0, 0);
    for (const region of history.regions) {
      if (isLassoRegion(region)) paintLassoRegion(cx, region, imgRect.width, imgRect.height, true);
    }
    for (const mark of history.marks) paintMark(cx, mark, imgRect.width, imgRect.height);
    if (draftMark) paintMark(cx, draftMark, imgRect.width, imgRect.height);
    if (draftLasso && draftLasso.points.length >= 2) {
      paintLassoRegion(cx, draftLasso, imgRect.width, imgRect.height, false);
    }
    if (draftBox && draftBox.width >= MIN_DRAG_UNIT && draftBox.height >= MIN_DRAG_UNIT) {
      paintRegionBox(cx, draftBox, imgRect.width, imgRect.height);
    }
  }, [history.regions, history.marks, draftMark, draftLasso, draftBox, imgRect]);

  const toUnit = (clientX: number, clientY: number, pressure: number): HighlightPoint | null => {
    const overlay = layer.current;
    if (!overlay || !imgRect || imgRect.width <= 0 || imgRect.height <= 0) return null;
    const base = overlay.getBoundingClientRect();
    const u = clampUnit((clientX - (base.left + imgRect.left)) / imgRect.width);
    const v = clampUnit((clientY - (base.top + imgRect.top)) / imgRect.height);
    return [u, v, pressure];
  };

  const applyEraseStep = (from: HighlightPoint, to: HighlightPoint) => {
    const drag = activeDrag.current;
    if (!drag || drag.kind !== "eraser") return;
    setHistory(prev => {
      const trimmed = trimMarksWithEraser(prev.marks, from, to, sizeRatio * 0.65);
      if (!trimmed.changed) return prev;
      drag.erased = true;
      const stillUsed = new Set(trimmed.marks.flatMap(m => m.kind === "brush" ? [m.color.id] : []));
      const nextNotes = { ...prev.brushNotes };
      for (const key of Object.keys(nextNotes) as (keyof typeof nextNotes)[]) {
        if (!stillUsed.has(key)) delete nextNotes[key];
      }
      return { ...prev, marks: trimmed.marks, brushNotes: nextNotes };
    });
  };

  const onCanvasDown = (event: PointerEvent<HTMLCanvasElement>) => {
    if (inFlight || event.button !== 0 || activeDrag.current) return;
    if (event.nativeEvent.getModifierState?.("Space")) return;
    const pt = toUnit(event.clientX, event.clientY, event.pressure);
    if (!pt) return;
    event.preventDefault();
    layer.current?.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture(event.pointerId);

    if (tool === "brush") {
      const pressed = event.pointerType === "pen";
      const points: HighlightPoint[] = [pt];
      activeDrag.current = { kind: "brush", pointer: event.pointerId, pressed, points };
      setDraftMark({ kind: "brush", color: brushColor, sizeRatio, pressed, points });
    } else if (tool === "eraser") {
      activeDrag.current = {
        kind: "eraser",
        pointer: event.pointerId,
        lastPt: pt,
        startSnapshot: snapshotOf(historyRef.current),
        erased: false,
      };
      applyEraseStep(pt, pt);
    } else if (tool === "lasso") {
      const color = nextRegionColor(history.regions);
      const clamped = clampLassoDrawPoint([], [pt[0], pt[1]], modelConstraint?.cropLimit ?? null, history.regions);
      const points: LassoPoint[] = [clamped];
      activeDrag.current = { kind: "new-lasso", pointer: event.pointerId, color, points };
      setDraftLasso({ color, points });
    } else {
      const color = nextRegionColor(history.regions);
      const start: readonly [number, number] = [pt[0], pt[1]];
      activeDrag.current = { kind: "new-region", pointer: event.pointerId, color, start };
      setDraftBox({ color, left: pt[0], top: pt[1], width: 0, height: 0 });
    }
  };

  const onCanvasMove = (event: PointerEvent<HTMLCanvasElement>) => {
    const drag = activeDrag.current;
    if (!drag || drag.pointer !== event.pointerId) return;

    if (drag.kind === "brush") {
      const coalesced = event.nativeEvent.getCoalescedEvents?.() ?? [];
      const rawEvents = coalesced.length > 0 ? coalesced : [event.nativeEvent];
      for (const step of rawEvents) {
        const pt = toUnit(step.clientX, step.clientY, step.pressure);
        if (pt) drag.points.push(pt);
      }

      setDraftMark({ kind: "brush", color: brushColor, sizeRatio, pressed: drag.pressed, points: [...drag.points] });
    } else if (drag.kind === "eraser") {
      const pt = toUnit(event.clientX, event.clientY, event.pressure);
      if (!pt) return;
      applyEraseStep(drag.lastPt, pt);
      drag.lastPt = pt;
    } else if (drag.kind === "new-lasso") {
      const coalesced = event.nativeEvent.getCoalescedEvents?.() ?? [];
      const rawEvents = coalesced.length > 0 ? coalesced : [event.nativeEvent];
      const limit = modelConstraint?.cropLimit ?? null;
      for (const step of rawEvents) {
        const pt = toUnit(step.clientX, step.clientY, step.pressure);
        if (!pt) continue;
        const clamped = clampLassoDrawPoint(drag.points, [pt[0], pt[1]], limit, history.regions);
        const prev = drag.points[drag.points.length - 1];
        if (!prev || Math.hypot(clamped[0] - prev[0], clamped[1] - prev[1]) >= 0.002) {
          drag.points.push(clamped);
        }
      }
      setDraftLasso({ color: drag.color, points: [...drag.points] });
    } else if (drag.kind === "new-region") {
      const pt = toUnit(event.clientX, event.clientY, event.pressure);
      if (!pt) return;
      const box = clampNewUnitBox(
        drag.start,
        [pt[0], pt[1]],
        modelConstraint?.cropLimit ?? null,
        history.regions,
      );
      setDraftBox({ color: drag.color, ...box });
    }
  };

  const onCanvasUp = (event: PointerEvent<HTMLCanvasElement>) => {
    const drag = activeDrag.current;
    if (!drag || drag.pointer !== event.pointerId) return;
    activeDrag.current = null;

    if (drag.kind === "brush") {
      if (drag.points.length > 0) {
        const mark: HighlightMark = {
          kind: "brush",
          color: brushColor,
          sizeRatio,
          pressed: drag.pressed,
          points: drag.points,
        };
        setHistory(prev => addHighlightMark(prev, mark));
      }

      setDraftMark(null);
    } else if (drag.kind === "eraser") {
      if (drag.erased) {
        const snap = drag.startSnapshot;
        setHistory(prev => recordHighlightSnapshot(prev, snap));
      }
    } else if (drag.kind === "new-lasso") {
      const pt = toUnit(event.clientX, event.clientY, event.pressure);
      if (pt) {
        const clamped = clampLassoDrawPoint(drag.points, [pt[0], pt[1]], modelConstraint?.cropLimit ?? null, history.regions);
        drag.points.push(clamped);
      }
      const id = `r-${nextRegionSeq++}`;
      const created = createLassoRegion(id, drag.points, drag.color);
      setDraftLasso(null);
      if (created) {
        setHistory(prev => addColorRegion(prev, created));
        onFocusRegion?.(id);
      }
    } else if (drag.kind === "new-region") {
      const pt = toUnit(event.clientX, event.clientY, event.pressure) ?? [drag.start[0], drag.start[1], 0.5];
      const limit = modelConstraint?.cropLimit ?? null;
      const box = clampNewUnitBox(drag.start, [pt[0], pt[1]], limit, history.regions);
      const minDragU = limit ? Math.min(MIN_DRAG_UNIT, limit.maxSpanU) : MIN_DRAG_UNIT;
      const minDragV = limit ? Math.min(MIN_DRAG_UNIT, limit.maxSpanV) : MIN_DRAG_UNIT;
      const id = `r-${nextRegionSeq++}`;
      const created: ColorRegion = box.width >= minDragU && box.height >= minDragV
        ? { id, color: drag.color, ...box, note: "" }
        : createClampedPointRegion(id, pt[0], pt[1], drag.color, limit, history.regions);
      setHistory(prev => addColorRegion(prev, created));
      setDraftBox(null);
      onFocusRegion?.(id);
    }
  };

  const onCanvasCancel = (event: PointerEvent<HTMLCanvasElement>) => {
    if (activeDrag.current?.pointer !== event.pointerId) return;
    activeDrag.current = null;
    setDraftMark(null);
    setDraftLasso(null);
    setDraftBox(null);
  };

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!commandKey(event) || event.altKey || event.key.toLowerCase() !== "z") return;
      if (inFlight) return;
      const overlay = layer.current;
      if (!overlay || overlay.closest("[inert]")) return;
      const scope = overlay.closest(".cc-studio, .cc-beside-pictures, #viewer") ?? overlay;
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
        if (!scope.contains(target) || target.value.length > 0) return;
      } else if (!(target instanceof Node && scope.contains(target))) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      overlay.focus({ preventScroll: true });
      setHistory(event.shiftKey ? redoHighlight : undoHighlight);
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [setHistory]);

  const lockedPolyList = flight?.lockedPolygons ?? [];
  const totalLockedTargets = (flight?.lockedBoxes.length ?? 0) + lockedPolyList.length;
  const showSpotlight = Boolean(inFlight && imgRect && flight.scope !== "full" && totalLockedTargets > 0);
  const scopeStatus = flight?.scope === "crop"
    ? "Cropped region · outside pixels locked"
    : flight?.scope === "lock"
      ? `Outside pixels locked${totalLockedTargets > 1 ? ` · ${totalLockedTargets} areas` : ""}`
      : "Whole image";

  const draftPreviewRect = useMemo(() => {
    if (draftBox && draftBox.width > 0 && draftBox.height > 0) return draftBox;
    if (draftLasso && draftLasso.points.length >= 2) {
      const b = lassoBounds(draftLasso.points);
      if (b.width > 0 && b.height > 0) return b;
    }
    return null;
  }, [draftBox, draftLasso]);

  const activeFrame = useMemo(() => {
    if (!modelConstraint) return null;
    if (draftPreviewRect) {
      return computeModelInputFrame(
        modelConstraint.model,
        modelConstraint.baseWidth,
        modelConstraint.baseHeight,
        modelConstraint.scope,
        history,
        draftPreviewRect,
      );
    }
    return modelConstraint.frame;
  }, [modelConstraint, draftPreviewRect, history]);

  const minorIdleAlignment = Boolean(
    activeFrame
      && (activeFrame.kind === "padded" || activeFrame.kind === "scaled")
      && modelConstraint?.model.maxImages !== 1
      && Math.abs(activeFrame.width - 1) < 0.05
      && Math.abs(activeFrame.height - 1) < 0.05,
  );

  const showModelFrame = Boolean(
    !inFlight
      && imgRect
      && activeFrame
      && (
        anyMarks
        || draftPreviewRect !== null
        || modelConstraint?.scope === "crop"
        || (activeFrame.kind !== "native" && !minorIdleAlignment)
      ),
  );
  const renderedFrameRect = useMemo(() => {
    if (!imgRect || !activeFrame) return null;
    let left = imgRect.left + activeFrame.left * imgRect.width;
    let top = imgRect.top + activeFrame.top * imgRect.height;
    let right = left + activeFrame.width * imgRect.width;
    let bottom = top + activeFrame.height * imgRect.height;
    if (layerSize && layerSize.width > 8 && layerSize.height > 8) {
      left = Math.max(2, left);
      top = Math.max(2, top);
      right = Math.min(layerSize.width - 2, right);
      bottom = Math.min(layerSize.height - 2, bottom);
    }
    return {
      left,
      top,
      width: Math.max(12, right - left),
      height: Math.max(12, bottom - top),
    };
  }, [imgRect, activeFrame, layerSize]);

  if (modelConstraint?.scope === "expand" || flight?.scope === "expand") {
    return <ImageExpandOverlay
      container={container}
      baseSize={modelConstraint ? { width: modelConstraint.baseWidth, height: modelConstraint.baseHeight } : null}
      padding={modelConstraint?.expandPadding ?? { top: 125, right: 125, bottom: 125, left: 125 }}
      onChangePadding={next => modelConstraint?.onExpandPaddingChange?.(next)}
      flight={flight}
    />;
  }

  return <div
    ref={layer}
    tabIndex={-1}
    className={`cc-iedit-layer${inFlight ? " in-flight" : ""}`}
    role="region"
    aria-label="Mark regions on the picture to edit"
  >
    <div className="cc-iedit-tools" hidden={inFlight} onPointerDown={e => e.stopPropagation()}>
      <div className="cc-iedit-group" role="group" aria-label="Edit marking mode">
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Point or drag a colored region box"
          title="Box (click or drag)"
          aria-pressed={tool === "region"}
          onClick={() => setTool("region")}
        ><PinBoxIcon /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Draw a freeform colored lasso"
          title="Lasso (drag freeform loop)"
          aria-pressed={tool === "lasso"}
          onClick={() => setTool("lasso")}
        ><LassoIcon /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Brush highlight"
          title="Brush highlight"
          aria-pressed={tool === "brush"}
          onClick={() => setTool("brush")}
        ><Icon name="highlight" size={14} /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Erase marks"
          title="Erase marks"
          aria-pressed={tool === "eraser"}
          onClick={() => setTool("eraser")}
        ><Icon name="eraser" size={14} /></button>
      </div>

      {tool === "brush" && <>
        <span className="cc-iedit-sep" aria-hidden="true" />
        <div className="cc-iedit-group" role="group" aria-label="Brush color">
          {REGION_COLORS.map(swatch => <button
            key={swatch.id}
            type="button"
            className="cc-iedit-swatch"
            aria-label={swatch.label}
            title={swatch.label}
            aria-pressed={brushColor.id === swatch.id}
            onClick={() => setBrushColor(swatch)}
          ><i style={{ background: swatch.stroke }} /></button>)}
        </div>
      </>}

      {(tool === "brush" || tool === "eraser") && <>
        <span className="cc-iedit-sep" aria-hidden="true" />
        <div className="cc-iedit-group" role="group" aria-label={tool === "eraser" ? "Eraser size" : "Brush size"}>
          {HIGHLIGHT_SIZES.map(s => <button
            key={s.name}
            type="button"
            className="cc-iedit-btn"
            aria-label={s.name}
            title={s.name}
            aria-pressed={sizeRatio === s.ratio}
            onClick={() => setSizeRatio(s.ratio)}
          ><i className="cc-iedit-dot" style={{ width: s.dot, height: s.dot }} /></button>)}
        </div>
      </>}

      <span className="cc-iedit-sep" aria-hidden="true" />
      <div className="cc-iedit-group" role="group" aria-label="Mark history">
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Undo mark"
          title="Undo (⌘Z)"
          disabled={history.past.length === 0}
          onClick={() => setHistory(undoHighlight)}
        ><Icon name="undo" size={14} /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Redo mark"
          title="Redo (⇧⌘Z)"
          disabled={history.future.length === 0}
          onClick={() => setHistory(redoHighlight)}
        ><Icon name="redo" size={14} /></button>
        <button
          type="button"
          className="cc-iedit-btn"
          aria-label="Clear marks"
          title="Clear all marks"
          disabled={!anyMarks}
          onClick={() => setHistory(clearHighlights)}
        ><Icon name="remove" size={13} /></button>
      </div>
    </div>

    {zoomPct > 100 && <button
      type="button"
      className="cc-iedit-zoom"
      aria-label={`Reset zoom from ${zoomPct}%`}
      title="Reset zoom to 100%"
      onPointerDown={e => e.stopPropagation()}
      onClick={() => container.current?.dispatchEvent(new CustomEvent("thingy:zoom-reset"))}
    ><span>{`${zoomPct}%`}</span><ResetZoomIcon /></button>}

    {imgRect && showSpotlight && flight && <>
      <svg
        className="cc-iedit-veil"
        aria-hidden="true"
        viewBox={`0 0 ${Math.max(1, imgRect.width)} ${Math.max(1, imgRect.height)}`}
        style={{
          left: imgRect.left,
          top: imgRect.top,
          width: imgRect.width,
          height: imgRect.height,
        }}
      >
        <defs>
          <mask id={veilMaskId}>
            <rect x="0" y="0" width={imgRect.width} height={imgRect.height} fill="white" />
            {flight.lockedBoxes.map((box, idx) => <rect
              key={idx}
              x={box.left * imgRect.width}
              y={box.top * imgRect.height}
              width={box.width * imgRect.width}
              height={box.height * imgRect.height}
              rx="6"
              fill="black"
            />)}
            {lockedPolyList.map((pts, idx) => <polygon
              key={`poly:${idx}`}
              points={pts.map(([u, v]) => `${u * imgRect.width},${v * imgRect.height}`).join(" ")}
              fill="black"
            />)}
          </mask>
        </defs>
        <rect
          x="0"
          y="0"
          width={imgRect.width}
          height={imgRect.height}
          fill="rgba(7, 8, 12, 0.56)"
          mask={`url(#${veilMaskId})`}
        />
      </svg>
      <span
        className="cc-iedit-lock-pill"
        style={{ left: imgRect.left + 10, top: imgRect.top + 10 }}
        aria-hidden="true"
      >{flight.scope === "crop" ? "Crop detail · outside locked" : "Outside pixels locked"}</span>
    </>}

    {imgRect && inFlight && flight.scope === "full" && <div
      className="cc-iedit-whole-shimmer"
      aria-hidden="true"
      style={{
        left: imgRect.left,
        top: imgRect.top,
        width: imgRect.width,
        height: imgRect.height,
      }}
    />}

    {imgRect && inFlight && history.regions.length === 0 && flight.lockedBoxes.map((box, idx) => <div
      key={`brush-synth:${idx}`}
      className="cc-iedit-brush-synth"
      aria-hidden="true"
      style={{
        left: imgRect.left + box.left * imgRect.width,
        top: imgRect.top + box.top * imgRect.height,
        width: box.width * imgRect.width,
        height: box.height * imgRect.height,
      }}
    ><span className="cc-iedit-synth"><i className="cc-iedit-scan" /></span></div>)}

    {imgRect && justCompleted && !inFlight && <div
      className="cc-iedit-reveal"
      aria-hidden="true"
      style={{
        left: imgRect.left,
        top: imgRect.top,
        width: imgRect.width,
        height: imgRect.height,
      }}
    />}

    {showModelFrame && activeFrame && renderedFrameRect && <div
      className={`cc-iedit-mframe ${activeFrame.kind}`}
      data-frame-kind={activeFrame.kind}
      aria-label="Model input frame"
      title={activeFrame.detail}
      style={{
        left: renderedFrameRect.left,
        top: renderedFrameRect.top,
        width: renderedFrameRect.width,
        height: renderedFrameRect.height,
      }}
    >
      {activeFrame.kind === "padded" && imgRect && (() => {
        const innerLeft = Math.max(0, Math.min(renderedFrameRect.width, imgRect.left - renderedFrameRect.left));
        const innerTop = Math.max(0, Math.min(renderedFrameRect.height, imgRect.top - renderedFrameRect.top));
        const innerRight = Math.max(innerLeft, Math.min(renderedFrameRect.width, imgRect.left + imgRect.width - renderedFrameRect.left));
        const innerBottom = Math.max(innerTop, Math.min(renderedFrameRect.height, imgRect.top + imgRect.height - renderedFrameRect.top));
        const rightWidth = renderedFrameRect.width - innerRight;
        const bottomHeight = renderedFrameRect.height - innerBottom;
        const middleHeight = innerBottom - innerTop;
        return <>
          {innerTop >= 2 && <span className="cc-iedit-mframe-pad" style={{ left: 0, top: 0, width: renderedFrameRect.width, height: innerTop }} />}
          {bottomHeight >= 2 && <span className="cc-iedit-mframe-pad" style={{ left: 0, top: innerBottom, width: renderedFrameRect.width, height: bottomHeight }} />}
          {innerLeft >= 2 && middleHeight > 0 && <span className="cc-iedit-mframe-pad" style={{ left: 0, top: innerTop, width: innerLeft, height: middleHeight }} />}
          {rightWidth >= 2 && middleHeight > 0 && <span className="cc-iedit-mframe-pad" style={{ left: innerRight, top: innerTop, width: rightWidth, height: middleHeight }} />}
        </>;
      })()}
      <span className="cc-iedit-mframe-tag">{activeFrame.badge}</span>
    </div>}

    {imgRect && <canvas
      ref={canvasRef}
      className="cc-iedit-canvas"
      data-owns-touch=""
      aria-label="Highlight canvas"
      style={{
        left: imgRect.left,
        top: imgRect.top,
        width: imgRect.width,
        height: imgRect.height,
        pointerEvents: inFlight ? "none" : undefined,
      }}
      onPointerDown={onCanvasDown}
      onPointerMove={onCanvasMove}
      onPointerUp={onCanvasUp}
      onPointerCancel={onCanvasCancel}
    />}

    {imgRect && history.regions.map(region => {
      const lasso = isLassoRegion(region);
      const shapeWord = lasso ? "lasso" : "box";
      return <div
        key={region.id}
        className={`cc-iedit-region${lasso ? " lasso" : ""}${inFlight ? " generating" : ""}`}
        data-owns-touch=""
        style={{
          left: imgRect.left + region.left * imgRect.width,
          top: imgRect.top + region.top * imgRect.height,
          width: region.width * imgRect.width,
          height: region.height * imgRect.height,
          borderColor: lasso ? "transparent" : region.color.stroke,
          backgroundColor: lasso ? "transparent" : region.color.fill,
          pointerEvents: !inFlight && (tool === "region" || tool === "lasso") ? undefined : "none",
        }}
        onPointerDown={event => {
          if (event.button !== 0 || (event.target as Element).closest("button, .cc-iedit-rh")) return;
          const pt = toUnit(event.clientX, event.clientY, event.pressure);
          if (!pt) return;
          if (lasso && tool === "lasso" && !pointInLasso(pt[0], pt[1], region.points)) {
            const canvas = canvasRef.current;
            if (!canvas) return;
            event.preventDefault();
            event.stopPropagation();
            layer.current?.focus({ preventScroll: true });
            canvas.setPointerCapture(event.pointerId);
            const color = nextRegionColor(history.regions);
            const clamped = clampLassoDrawPoint([], [pt[0], pt[1]], modelConstraint?.cropLimit ?? null, history.regions);
            const points: LassoPoint[] = [clamped];
            activeDrag.current = { kind: "new-lasso", pointer: event.pointerId, color, points };
            setDraftLasso({ color, points });
            return;
          }
          event.preventDefault();
          event.stopPropagation();
          event.currentTarget.setPointerCapture(event.pointerId);
          activeDrag.current = {
            kind: "move-region",
            pointer: event.pointerId,
            id: region.id,
            startU: pt[0],
            startV: pt[1],
            origLeft: region.left,
            origTop: region.top,
            width: region.width,
            height: region.height,
            origPoints: lasso ? region.points : null,
            startSnapshot: snapshotOf(historyRef.current),
            moved: false,
          };
          onFocusRegion?.(region.id);
        }}
        onPointerMove={event => {
          const drag = activeDrag.current;
          if (!drag || drag.pointer !== event.pointerId) return;
          if (drag.kind !== "move-region" && drag.kind !== "resize-region") return;
          if (drag.id !== region.id) return;
          const pt = toUnit(event.clientX, event.clientY, event.pressure);
          if (!pt) return;

          if (drag.kind === "move-region") {
            const otherBoxes = history.regions.filter(item => item.id !== region.id);
            const targetLeft = drag.origLeft + (pt[0] - drag.startU);
            const targetTop = drag.origTop + (pt[1] - drag.startV);
            if (drag.origPoints) {
              const movedLasso = moveLassoRegion(
                { left: drag.origLeft, top: drag.origTop, width: drag.width, height: drag.height },
                drag.origPoints,
                targetLeft,
                targetTop,
                modelConstraint?.cropLimit ?? null,
                otherBoxes,
              );
              if (movedLasso.left !== region.left || movedLasso.top !== region.top) {
                drag.moved = true;
                setHistory(prev => updateColorRegion(prev, region.id, movedLasso));
              }
            } else {
              const moved = clampMovedUnitPosition(
                targetLeft,
                targetTop,
                drag.width,
                drag.height,
                modelConstraint?.cropLimit ?? null,
                otherBoxes,
              );
              if (moved.left !== region.left || moved.top !== region.top) {
                drag.moved = true;
                setHistory(prev => updateColorRegion(prev, region.id, moved));
              }
            }
          } else if (drag.kind === "resize-region") {
            const otherBoxes = history.regions.filter(item => item.id !== region.id);
            const next = clampResizedUnitBox(
              drag.orig,
              drag.dir,
              pt[0],
              pt[1],
              MIN_RESIZE_UNIT,
              modelConstraint?.cropLimit ?? null,
              otherBoxes,
            );
            if (next.left !== region.left || next.top !== region.top || next.width !== region.width || next.height !== region.height) {
              drag.moved = true;
              setHistory(prev => updateColorRegion(prev, region.id, next));
            }
          }
        }}
        onPointerUp={event => {
          const drag = activeDrag.current;
          if (!drag || drag.pointer !== event.pointerId) return;
          activeDrag.current = null;
          if ((drag.kind === "move-region" || drag.kind === "resize-region") && drag.moved) {
            const snap = drag.startSnapshot;
            setHistory(prev => recordHighlightSnapshot(prev, snap));
          }
        }}
        onPointerCancel={event => {
          if (activeDrag.current?.pointer === event.pointerId) activeDrag.current = null;
        }}
      >
        {inFlight && <span
          className="cc-iedit-synth"
          aria-hidden="true"
          style={lasso ? { clipPath: lassoClipPath(region, region.points) } : undefined}
        ><i className="cc-iedit-scan" style={{ background: region.color.stroke }} /></span>}
        <span className="cc-iedit-region-tag" style={{ background: region.color.stroke }}>
          <button
            type="button"
            className="cc-iedit-tag-cycle"
            aria-label={`Change ${region.color.label.toLowerCase()} ${shapeWord} color`}
            title={`Click to cycle ${shapeWord} color`}
            disabled={inFlight}
            onClick={event => {
              event.stopPropagation();
              setHistory(prev => updateColorRegion(prev, region.id, { color: cycleRegionColor(region.color) }, true));
            }}
          >{lasso ? `${region.color.label} lasso` : region.color.label}</button>
          {!inFlight && <button
            type="button"
            aria-label={`Remove ${region.color.label.toLowerCase()} region`}
            onClick={event => {
              event.stopPropagation();
              setHistory(prev => removeColorRegion(prev, region.id));
            }}
          >×</button>}
        </span>
        {!inFlight && !lasso && RESIZE_DIRS.map(dir => <span
          key={dir}
          data-dir={dir}
          aria-label={`Resize ${region.color.label.toLowerCase()} box ${dir}`}
          className={`cc-iedit-rh cc-iedit-rh-${dir}`}
          style={{ borderColor: region.color.stroke }}
          onPointerDown={event => {
            if (event.button !== 0) return;
            event.preventDefault();
            event.stopPropagation();
            const boxEl = event.currentTarget.parentElement;
            boxEl?.setPointerCapture(event.pointerId);
            activeDrag.current = {
              kind: "resize-region",
              pointer: event.pointerId,
              id: region.id,
              dir,
              orig: { left: region.left, top: region.top, width: region.width, height: region.height },
              startSnapshot: snapshotOf(historyRef.current),
              moved: false,
            };
          }}
        />)}
      </div>;
    })}

    {inFlight && flight && <div
      className="cc-iedit-flight"
      role="status"
      aria-live="polite"
      onPointerDown={e => e.stopPropagation()}
    >
      <span className="cc-iedit-orbit" aria-hidden="true" />
      <div className="cc-iedit-flight-copy">
        <strong>{`Generating ${flight.nextBadge}`}</strong>
        <span>{`${flight.modelLabel} · ${scopeStatus}`}</span>
      </div>
      <time className="cc-iedit-timer">{elapsed}</time>
      <button
        type="button"
        className="cc-iedit-cancel"
        aria-label="Cancel image edit"
        title="Cancel edit"
        onClick={flight.cancel}
      ><StopSquareIcon /></button>
    </div>}

    {showIdleHint && !inFlight && !anyMarks && !draftMark && !draftLasso && !draftBox && zoomPct === 100 && <div className="cc-iedit-hint" role="status">
      Click or drag to mark a box · ⌘+scroll to zoom
    </div>}
  </div>;
}

// ---------- Multi-modification edit bar + model picker + pixel lock ----------

const SCOPE_OPTIONS: readonly {
  id: EditScope;
  label: string;
  needsMarks: boolean;
  title: string;
  detail: string;
}[] = [
  {
    id: "full",
    label: "Whole",
    needsMarks: false,
    title: "Whole image",
    detail: "Sends the full picture. Unmarked areas can subtly shift to match lighting or style.",
  },
  {
    id: "lock",
    label: "Lock rest",
    needsMarks: true,
    title: "Lock unmarked pixels",
    detail: "Composites only your marked areas onto the original pixels so everything outside stays untouched.",
  },
  {
    id: "crop",
    label: "Crop",
    needsMarks: true,
    title: "Crop to marked area",
    detail: "Sends a tight crop around your marks for fine detail work, then stitches it back into the full picture.",
  },
  {
    id: "expand",
    label: "Expand",
    needsMarks: false,
    title: "Expand canvas (outpaint)",
    detail: "Extends the canvas outward to a wider or taller aspect ratio while keeping original interior pixels locked.",
  },
];

const SIZE_HELP: Record<"auto" | EditResolution, { title: string; detail: string }> = {
  auto: {
    title: "Auto resolution",
    detail: "Uses the model's native resolution (and preserves exact base dimensions when unmarked pixels are locked).",
  },
  "512": {
    title: "512 (~512 px)",
    detail: "Compact fast output around 512 px on the longest side.",
  },
  "1K": {
    title: "1K (~1000 px)",
    detail: "Fastest generation around 1000 px on the longest side.",
  },
  "2K": {
    title: "2K (~2000 px)",
    detail: "Sharp standard output around 2000 px on the longest side.",
  },
  "4K": {
    title: "4K (~4000 px)",
    detail: "High-detail output around 4000 px on the longest side.",
  },
  "1024x1024": {
    title: "1024 × 1024 px",
    detail: "Native 1024 × 1024 px square output.",
  },
};

export interface ReusedEditDraft {
  readonly seq: number;
  readonly wholeNote: string;
  readonly scope: EditScope;
  readonly hasMarks: boolean;
}

export interface StudioPhotoDraft {
  readonly highlights: HighlightHistory;
  readonly wholeNote: string;
  readonly userScope: EditScope | null;
}

/// Attaches `pic` (either an in-memory data URI or a kept server `PicFile`) into the chat composer's
/// attached pictures without sending a prompt automatically.
async function addViewerPicToChat(pic: ViewerPic): Promise<boolean> {
  let dataUrl: string | null = null;
  const label = pictureName(pic) || "Photo";

  if (pic.file) {
    dataUrl = await loadPic(pic.file.id, pic.file.mime);
  } else if (pic.url.startsWith("data:")) {
    dataUrl = pic.url;
  } else if (pic.url) {
    const img = await loadImageElement(pic.url);
    if (img) dataUrl = shrinkSource(img, img.naturalWidth, img.naturalHeight, 0.9);
  }

  if (!dataUrl) {
    attachError(`${label} is still loading. Try again in a moment.`);
    return false;
  }

  if (dataUrl.length > MAX_TOTAL_PIC_CHARS) {
    const img = await loadImageElement(dataUrl);
    if (img) {
      dataUrl = shrinkSource(img, img.naturalWidth, img.naturalHeight, 0.9);
    }
  }

  if (attached.pics.includes(dataUrl)) {
    drawAttached();
    return true;
  }

  return attachPicture(dataUrl);
}

export function ImageEditBar({
  layout = "bottom",
  allowMultiCompare = false,
  attachedAt = null,
  attachedUrl = null,
  companion = null,
  companionContainer,
  container,
  group = null,
  picture,
  iteration,
  nextBadge = "v1",
  stageKey = "single",
  flightTargetKey,
  studioKey = null,
  albumSlotIndex = null,
  photoName: targetPhotoName,
  controlledWholeNote,
  onWholeNoteChange,
  controlledUserScope,
  onUserScopeChange,
  onFlightLaunched,
  onFlightFailedOrCancelled,
  onTargetSaved,
  history,
  setHistory,
  focusedRegionId,
  reusedDraft = null,
  retryTarget = null,
  retryOpenSeq = 0,
  onClearRetryTarget,
  onModelConstraintChange,
  onFlightChange,
  onSent,
}: {
  layout?: "bottom" | "sidebar";
  allowMultiCompare?: boolean;
  container: RefObject<HTMLDivElement | null>;
  group?: IterationGroup | null;
  picture: ViewerPic;
  attachedAt?: number | null;
  attachedUrl?: string | null;
  companion?: StudioCompanion | null;
  companionContainer?: RefObject<HTMLDivElement | null>;
  iteration: ImageIteration | null;
  nextBadge?: string;
  stageKey?: string;
  flightTargetKey?: string;
  studioKey?: number | null;
  albumSlotIndex?: number | null;
  photoName?: string;
  controlledWholeNote?: string;
  onWholeNoteChange?: (next: string) => void;
  controlledUserScope?: EditScope | null;
  onUserScopeChange?: (next: EditScope | null) => void;
  onFlightLaunched?: (targetKey: string, savedDraft: StudioPhotoDraft) => void;
  onFlightFailedOrCancelled?: (targetKey: string, savedDraft: StudioPhotoDraft) => void;
  onTargetSaved?: (saved: {
    targetKey: string;
    albumSlotIndex: number | null;
    sessionId: string;
    file: PicFile;
    extraFiles: readonly PicFile[];
    models: readonly (string | null)[];
  }) => void;
  history: HighlightHistory;
  setHistory(next: HighlightHistory | ((prev: HighlightHistory) => HighlightHistory)): void;
  focusedRegionId?: string | null;
  reusedDraft?: ReusedEditDraft | null;
  retryTarget?: ImageIteration | null;
  retryOpenSeq?: number;
  onClearRetryTarget?: () => void;
  onModelConstraintChange?: (constraint: ModelCanvasConstraint | null) => void;
  onFlightChange?: (flight: EditFlightState | null) => void;
  onSent(saved: {
    sessionId: string;
    file: PicFile;
    extraFiles: readonly PicFile[];
    models: readonly (string | null)[];
  }): void;
}) {
  const barRootRef = useRef<HTMLDivElement>(null);
  const { models, recent } = useImageEditModels();
  const mediaPrices = useStore(chatModels, state => state.mediaPrices);
  useEffect(() => { ensureChatModelsLoaded(); }, []);

  const [pickedModel, setSelectedModel] = useState<string | null | undefined>(undefined);
  const [compareModels, setCompareModels] = useState<readonly string[]>([]);
  const resolvedModel = pickedModel === undefined ? recent : pickedModel;
  const activeCompareModels = useMemo(() => {
    if (!allowMultiCompare) return [];
    if (compareModels.length > 0) return compareModels;
    return resolvedModel ? [resolvedModel] : [];
  }, [allowMultiCompare, compareModels, resolvedModel]);
  const [localUserScope, setLocalUserScope] = useState<EditScope | null>(null);
  const userScope = controlledUserScope !== undefined ? controlledUserScope : localUserScope;
  const setUserScope = (next: EditScope | null) => {
    if (onUserScopeChange) onUserScopeChange(next);
    else setLocalUserScope(next);
  };
  const [expandPadding, setExpandPadding] = useState<ExpandPadding1000>(() => (
    computeExpandPaddingForPreset("+25%", null)
  ));
  const [resolution, setResolution] = useState<EditResolution | null>(null);
  const [helpOpen, setHelpOpen] = useState(false);

  const activeModelOption = useMemo(
    () => resolveEditModelOption(models, resolvedModel),
    [models, resolvedModel],
  );
  const supportedSizes = activeModelOption.resolutions;
  const autoSize = supportedSizes.length === 0;
  const squareSize = supportedSizes.length === 1 && supportedSizes[0] === "1024x1024";
  const sizes: readonly EditResolution[] = squareSize
    ? ["1024x1024"]
    : (supportedSizes.includes("512")
      ? ["512", "1K", "2K", "4K"]
      : EDIT_RESOLUTIONS);
  const size = !autoSize && resolution && supportedSizes.includes(resolution) ? resolution : null;

  const [naturalSize, setNaturalSize] = useState<{ width: number; height: number } | null>(null);
  useLayoutEffect(() => {
    const host = container.current;
    if (!host) return;
    const measure = () => {
      const img = stageImageElement(host);
      setNaturalSize(
        img && !img.hasAttribute("data-preview") && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0
          ? { width: img.naturalWidth, height: img.naturalHeight }
          : null,
      );
    };
    measure();
    host.addEventListener("load", measure, true);
    const mo = new MutationObserver(measure);
    mo.observe(host, { childList: true, subtree: true, attributes: true, attributeFilter: ["src", "data-preview"] });
    return () => {
      host.removeEventListener("load", measure, true);
      mo.disconnect();
    };
  }, [container, picture, stageKey]);

  const preservesOriginal = Boolean(iteration?.fileId ?? picture.file?.id)
    || (!picture.file && picture.url.startsWith("data:"));
  const baseSize = useMemo(() => {
    if (!naturalSize) return null;
    return preservesOriginal ? naturalSize : fitSize(naturalSize.width, naturalSize.height, PIC_SIDE);
  }, [naturalSize, preservesOriginal]);
  const dimensions = baseSize ? `${baseSize.width} × ${baseSize.height} px` : null;

  const [localWholeNote, setLocalWholeNote] = useState<string>(() => attachedAt !== null ? (chatAsk.current?.value ?? "") : "");
  const wholeNote = controlledWholeNote !== undefined ? controlledWholeNote : localWholeNote;
  const setWholeNote = (next: string) => {
    if (onWholeNoteChange) onWholeNoteChange(next);
    else setLocalWholeNote(next);
  };
  const [localError, setLocalError] = useState<string | null>(null);
  const [localFailure, setLocalFailure] = useState<ImageEditFailureInfo | null>(null);
  const targetFlight = useStore(studioFlights, state => (
    flightTargetKey ? (state.flights[flightTargetKey] ?? null) : null
  ));
  const targetOutcome = useStore(studioFlights, state => (
    flightTargetKey ? (state.outcomes[flightTargetKey] ?? null) : null
  ));
  const error = localError ?? targetOutcome?.error ?? null;
  const failure = localFailure ?? targetOutcome?.failure ?? null;
  const setError = (next: string | null) => {
    setLocalError(next);
    if (next === null && flightTargetKey && targetOutcome?.error) {
      clearStudioFlightOutcome(flightTargetKey);
    }
  };
  const setFailure = (next: ImageEditFailureInfo | null) => {
    setLocalFailure(next);
    if (next === null && flightTargetKey && targetOutcome?.failure) {
      clearStudioFlightOutcome(flightTargetKey);
    }
  };
  const [appliedDraftSeq, setAppliedDraftSeq] = useState(0);
  if (reusedDraft && reusedDraft.seq !== appliedDraftSeq) {
    setAppliedDraftSeq(reusedDraft.seq);
    setWholeNote(reusedDraft.wholeNote);
    setUserScope(reusedDraft.hasMarks ? reusedDraft.scope : null);
    setLocalError(null);
    setLocalFailure(null);
    if (flightTargetKey) clearStudioFlightOutcome(flightTargetKey);
  }
  const [localApplying, setLocalApplying] = useState(false);
  const [localFlightState, setLocalFlightState] = useState<EditFlightState | null>(null);
  const applying = flightTargetKey ? targetFlight !== null : localApplying;
  const flightState: EditFlightState | null = flightTargetKey ? targetFlight : localFlightState;
  const elapsed = useFlightElapsed(flightState?.startedAt ?? null);
  const onFlightChangeRef = useRef(onFlightChange);
  onFlightChangeRef.current = onFlightChange;
  const onFlightLaunchedRef = useRef(onFlightLaunched);
  onFlightLaunchedRef.current = onFlightLaunched;
  const onFlightFailedRef = useRef(onFlightFailedOrCancelled);
  onFlightFailedRef.current = onFlightFailedOrCancelled;
  const onTargetSavedRef = useRef(onTargetSaved);
  onTargetSavedRef.current = onTargetSaved;
  const onSentRef = useRef(onSent);
  onSentRef.current = onSent;
  const updateLocalFlight = (next: EditFlightState | null) => {
    setLocalFlightState(next);
    onFlightChangeRef.current?.(next);
  };
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (!flightTargetKey) {
        onFlightChangeRef.current?.(null);
      }
    };
  }, [flightTargetKey]);
  const regionInputs = useRef<Map<string, HTMLInputElement>>(new Map());
  const brushInputs = useRef<Map<string, HTMLInputElement>>(new Map());
  const wholeInputRef = useRef<HTMLInputElement | HTMLTextAreaElement>(null);

  useLayoutEffect(() => {
    if (reusedDraft && !reusedDraft.hasMarks && reusedDraft.wholeNote.length > 0) {
      wholeInputRef.current?.focus();
    }
  }, [reusedDraft]);

  const hasMarks = hasAnyAnnotations(history);
  const brushColors = useMemo(() => distinctBrushColors(history.marks), [history.marks]);

  // If the user typed in the unmarked input first and then marked a box or brush stroke, carry their text into that mark.
  const prevHadMarks = useRef(hasMarks);
  useEffect(() => {
    const wasEmpty = !prevHadMarks.current;
    prevHadMarks.current = hasMarks;
    if (!wasEmpty || !hasMarks || !wholeNote.trim()) return;
    const text = wholeNote.trim();
    if (history.regions.length === 1 && !history.regions[0].note.trim()) {
      const id = history.regions[0].id;
      setHistory(prev => updateColorRegion(prev, id, { note: text }));
      setWholeNote("");
    } else if (history.regions.length === 0 && brushColors.length === 1 && !(history.brushNotes[brushColors[0].id] ?? "").trim()) {
      const colorId = brushColors[0].id;
      setHistory(prev => updateBrushNote(prev, colorId, text));
      setWholeNote("");
    }
  }, [hasMarks, history.regions, brushColors, history.brushNotes, wholeNote, setHistory]);

  const effectiveScope: EditScope = userScope === "expand"
    ? "expand"
    : (hasMarks ? (userScope ?? "lock") : "full");
  const isExpand = effectiveScope === "expand";
  const modelConstraint = useMemo(
    () => computeModelCanvasConstraint(
      activeModelOption,
      baseSize,
      effectiveScope,
      history,
      isExpand ? expandPadding : null,
      isExpand ? setExpandPadding : null,
    ),
    [activeModelOption, baseSize, effectiveScope, history, isExpand, expandPadding],
  );
  const onConstraintRef = useRef(onModelConstraintChange);
  onConstraintRef.current = onModelConstraintChange;
  useEffect(() => {
    onConstraintRef.current?.(modelConstraint);
  }, [modelConstraint]);
  useEffect(() => () => { onConstraintRef.current?.(null); }, []);

  const cropLimitKey = modelConstraint?.cropLimit
    ? `${modelConstraint.cropLimit.maxTilePixelsSide}:${modelConstraint.baseWidth}:${modelConstraint.baseHeight}`
    : null;
  useEffect(() => {
    const limit = modelConstraint?.cropLimit ?? null;
    if (!limit) return;
    setHistory(prev => clampHistoryToCropLimit(prev, limit));
  }, [cropLimitKey, setHistory]);

  const editBoxes = useMemo(
    () => collectEditBoxes(history, effectiveScope === "crop"),
    [history, effectiveScope],
  );
  const editPolygons = useMemo(
    () => (effectiveScope === "crop" ? [] : collectEditPolygons(history)),
    [history, effectiveScope],
  );
  const markCount = useMemo(() => collectEditBoxes(history, true).length, [history]);
  const lockedCount = editBoxes.length + editPolygons.length;
  const locked = !isExpand && hasMarks && (effectiveScope === "lock" || effectiveScope === "crop") && lockedCount > 0;
  const tooManyBoxes = locked && lockedCount > MAX_EDIT_BOXES;
  const crop = locked && effectiveScope === "crop";
  const hasRegionText = history.regions.some(r => r.note.trim().length > 0);
  const hasBrushText = brushColors.some(c => (history.brushNotes[c.id] ?? "").trim().length > 0);
  const canSubmit = isExpand
    ? hasExpandPadding(expandPadding)
    : (hasMarks
      ? (hasRegionText || hasBrushText || (history.regions.length === 0 && brushColors.length > 0))
      : wholeNote.trim().length > 0);
  const limitError = tooManyBoxes
    ? `Lock unmarked pixels supports up to ${MAX_EDIT_BOXES} marked boxes (${lockedCount} marked). Remove ${lockedCount - MAX_EDIT_BOXES} or switch to Whole.`
    : null;

  useLayoutEffect(() => {
    if (focusedRegionId) {
      const target = regionInputs.current.get(focusedRegionId);
      if (target) {
        target.focus();
      }
    }
  }, [focusedRegionId, history.regions.length]);

  useEffect(() => {
    setLocalError(null);
    setLocalFailure(null);
  }, [history, effectiveScope, wholeNote, flightTargetKey]);

  const retryModels = useMemo(() => {
    if (!failure) return [];
    const failedId = failure.model || resolvedModel;
    return models.filter(opt => opt.id !== failedId).slice(0, 3);
  }, [failure, models, resolvedModel]);

  const launchEditRequest = async (params: {
    readonly baseFileId: string | null;
    readonly baseImage: string | null;
    readonly guideImage: string | null;
    readonly referenceFileId: string | null;
    readonly referenceImage: string | null;
    readonly userMessage: string;
    readonly modelPrompt: string;
    readonly chosenModel: string | null;
    readonly extraModels: readonly string[];
    readonly batchModels: readonly (string | null)[];
    readonly size: string | null;
    readonly editBoxes: readonly { ymin: number; xmin: number; ymax: number; xmax: number }[];
    readonly editPolygons: readonly { points: readonly { x: number; y: number }[] }[];
    readonly cropEdit: boolean;
    readonly expandPadding: ExpandPadding1000 | null;
    readonly mentions: unknown[];
    readonly modelLabel: string;
    readonly flightBadge: string;
    readonly scope: EditScope;
    readonly lockedBoxes: readonly { left: number; top: number; width: number; height: number }[];
    readonly lockedPolygons: readonly (readonly LassoPoint[])[];
    readonly chips: readonly FlightChip[];
    readonly consumedPrimaryUrl: string | null;
    readonly consumedCompanionUrl: string | null;
    readonly isAttachedDraft: boolean;
    readonly savedDraft: StudioPhotoDraft;
  }) => {
    const boundStudioSession = imageStudio.getState().session?.chatSession ?? null;
    const wasNewChat = S.session === null && boundStudioSession === null;
    const targetSession = S.session ?? boundStudioSession ?? crypto.randomUUID();
    const requestId = crypto.randomUUID();
    const token = { aborted: false };
    const capturedTargetKey = flightTargetKey ?? null;
    const capturedStudioKey = studioKey;
    const capturedSlotIndex = albumSlotIndex;
    const capturedRootKey = group?.rootKey ?? (params.baseFileId ? `file:${params.baseFileId}` : null);
    const capturedThumbPic = picture;
    const capturedPhotoName = targetPhotoName ?? pictureName(picture);

    // Blur active text input inside the edit bar so pressing ArrowRight/ArrowLeft right after Enter
    // immediately switches photos without needing a click outside the input.
    if (capturedTargetKey && document.activeElement instanceof HTMLElement && barRootRef.current?.contains(document.activeElement)) {
      document.activeElement.blur();
    }

    const cancelFlight = () => {
      if (token.aborted) return;
      token.aborted = true;
      if (capturedTargetKey) {
        removeStudioFlight(capturedTargetKey, requestId);
        onFlightFailedRef.current?.(capturedTargetKey, params.savedDraft);
      } else if (mountedRef.current) {
        setLocalApplying(false);
        updateLocalFlight(null);
      }
      void invoke("cancel_image_edit", { requestId }).catch(() => {});
    };

    const flightDescriptor: EditFlightState = {
      startedAt: Date.now(),
      targetSession,
      modelLabel: params.modelLabel,
      scope: params.scope,
      lockedBoxes: params.lockedBoxes,
      lockedPolygons: params.lockedPolygons,
      chips: params.chips,
      nextBadge: params.flightBadge,
      cancel: cancelFlight,
    };

    if (capturedTargetKey) {
      registerStudioFlight({
        ...flightDescriptor,
        requestId,
        targetKey: capturedTargetKey,
        studioKey: capturedStudioKey,
        albumSlotIndex: capturedSlotIndex,
        rootKey: capturedRootKey,
        photoName: capturedPhotoName,
        thumbPic: capturedThumbPic,
      });
      onFlightLaunchedRef.current?.(capturedTargetKey, params.savedDraft);
    } else {
      setLocalApplying(true);
      updateLocalFlight(flightDescriptor);
    }

    try {
      const reply = await invoke<EditImageReplyInfo | null>("edit_image", {
        session: targetSession,
        requestId,
        inPlace: true,
        baseFileId: params.baseFileId,
        baseImage: params.baseImage,
        guideImage: params.guideImage,
        referenceFileId: params.referenceFileId,
        referenceImage: params.referenceImage,
        userMessage: params.userMessage,
        prompt: params.modelPrompt,
        model: params.chosenModel,
        extraModels: params.extraModels.length > 0 ? params.extraModels : undefined,
        size: params.size,
        editBoxes: params.editBoxes,
        editPolygons: params.editPolygons,
        cropEdit: params.cropEdit,
        expandPadding: params.expandPadding,
        name: null,
        mentions: params.mentions,
        botId: S.botId ?? null,
      });

      if (token.aborted) return;

      if (!reply) {
        const msg = "The server did not return an edit response.";
        if (capturedTargetKey) {
          finishStudioFlight(capturedTargetKey, requestId, {
            albumSlotIndex: capturedSlotIndex,
            rootKey: capturedRootKey,
            badge: null,
            error: msg,
            failure: null,
          });
          onFlightFailedRef.current?.(capturedTargetKey, params.savedDraft);
        } else if (mountedRef.current) {
          setLocalError(msg);
        }
        return;
      }

      if (reply.failure || !reply.file) {
        if (capturedTargetKey) {
          finishStudioFlight(capturedTargetKey, requestId, {
            albumSlotIndex: capturedSlotIndex,
            rootKey: capturedRootKey,
            badge: null,
            error: reply.failure ? null : "The image model returned no edited picture.",
            failure: reply.failure ?? null,
          });
          onFlightFailedRef.current?.(capturedTargetKey, params.savedDraft);
        } else if (mountedRef.current) {
          if (reply.failure) setLocalFailure(reply.failure);
          else setLocalError("The image model returned no edited picture.");
        }
        return;
      }

      for (let i = params.extraModels.length - 1; i >= 0; i--) {
        rememberModel(params.extraModels[i]);
      }
      rememberModel(params.chosenModel);
      const sessionId = reply.session_id;
      const savedFile = reply.file;
      const extraFiles = reply.extra_files ?? [];
      const silentEdits = reply.edits ?? [];
      const isSilentInPlace = silentEdits.length > 0;

      if (isSilentInPlace) {
        appendSessionStudioEdits(sessionId, silentEdits);
      }

      rebindImageStudioChatSession(sessionId);

      if (capturedTargetKey) {
        finishStudioFlight(capturedTargetKey, requestId, {
          albumSlotIndex: capturedSlotIndex,
          rootKey: capturedRootKey,
          badge: params.flightBadge,
          error: null,
          failure: null,
        });
        if (onTargetSavedRef.current) {
          onTargetSavedRef.current({
            targetKey: capturedTargetKey,
            albumSlotIndex: capturedSlotIndex,
            sessionId,
            file: savedFile,
            extraFiles,
            models: params.batchModels,
          });
        } else {
          onSentRef.current({ sessionId, file: savedFile, extraFiles, models: params.batchModels });
        }
      } else {
        onSentRef.current({ sessionId, file: savedFile, extraFiles, models: params.batchModels });
        if (mountedRef.current) {
          setWholeNote("");
          setHistory(EMPTY_HIGHLIGHTS);
          updateLocalFlight(null);
        }
      }

      if (isSilentInPlace) {
        // Silent in-place Photo Studio version: keep the chat transcript and user draft untouched!
        if (S.session === null) {
          S.session = sessionId;
        }
        if (params.isAttachedDraft && params.consumedPrimaryUrl) {
          const attachIdx = attached.pics.indexOf(params.consumedPrimaryUrl);
          if (attachIdx >= 0) {
            const updatedDataUrl = await loadPic(savedFile.id, savedFile.mime);
            if (updatedDataUrl && updatedDataUrl.length <= MAX_TOTAL_PIC_CHARS && attached.pics[attachIdx] === params.consumedPrimaryUrl) {
              attached.pics[attachIdx] = updatedDataUrl;
              drawAttached();
            }
          }
        }
      } else {
        // Legacy fallback when connected to an older server (or mock test) that saved a chat turn.
        if (params.isAttachedDraft) {
          if (params.consumedPrimaryUrl) unattachPictureUrl(params.consumedPrimaryUrl);
          else if (attachedAt !== null && attachedAt >= 0 && attachedAt < attached.pics.length) unattach(attachedAt);
          if (chatAsk.current?.value.trim()) setAsk("");
        }
        if (params.consumedCompanionUrl) {
          unattachPictureUrl(params.consumedCompanionUrl);
        }
        if (wasNewChat || S.session !== sessionId) {
          S.session = sessionId;
          touch(sessionId, params.userMessage || "Image edit");
          await openSession(sessionId);
        } else {
          touch(sessionId);
          await refreshSession(sessionId);
        }
      }
    } catch (err) {
      if (token.aborted) return;
      const msg = err instanceof Error ? err.message : String(err);
      if (/cancel/i.test(msg)) return;
      if (capturedTargetKey) {
        finishStudioFlight(capturedTargetKey, requestId, {
          albumSlotIndex: capturedSlotIndex,
          rootKey: capturedRootKey,
          badge: null,
          error: msg,
          failure: null,
        });
        onFlightFailedRef.current?.(capturedTargetKey, params.savedDraft);
      } else if (mountedRef.current) {
        setLocalError(msg);
      }
    } finally {
      if (!capturedTargetKey && !token.aborted && mountedRef.current) {
        setLocalApplying(false);
        updateLocalFlight(null);
      }
    }
  };

  const commit = async (modelOverride?: string | null) => {
    if (!canSubmit || tooManyBoxes || applying) return;
    setError(null);
    setFailure(null);

    const isMultiBatch = modelOverride === undefined && allowMultiCompare && activeCompareModels.length >= 2;
    const chosenModel = modelOverride !== undefined
      ? modelOverride
      : (isMultiBatch ? activeCompareModels[0] : resolvedModel);
    const extraModels = isMultiBatch ? activeCompareModels.slice(1, MAX_COMPARE_MODELS) : [];
    const batchModels: readonly (string | null)[] = [chosenModel, ...extraModels];
    const fileId = iteration?.fileId ?? picture.file?.id ?? null;
    const targetName = picture.file?.name ?? iteration?.name ?? pictureName(picture);
    const isAttachedDraft = (attachedUrl !== null || attachedAt !== null) && fileId === null;

    let cleanUrl: string | null = null;
    if (fileId === null) {
      cleanUrl = !picture.file && picture.url.startsWith("data:")
        ? picture.url
        : renderCleanPictureFromStage(container.current);
      if (!cleanUrl) {
        setError("Wait for the picture to load before editing.");
        return;
      }
    }

    let guideUrl: string | null = null;
    if (hasMarks && !isExpand) {
      guideUrl = renderGuideFromStage(container.current, history);
      if (!guideUrl) {
        setError("Could not capture the marked regions.");
        return;
      }
    }

    const referencePic = companion?.picture ?? null;
    const referenceFileId = referencePic?.file?.id ?? null;
    let referenceImage: string | null = null;
    if (referencePic && referenceFileId === null) {
      referenceImage = !referencePic.file && referencePic.url.startsWith("data:")
        ? referencePic.url
        : renderCleanPictureFromStage(companionContainer?.current ?? null);
    }

    if ((cleanUrl?.length ?? 0) + (guideUrl?.length ?? 0) + (referenceImage?.length ?? 0) > MAX_TOTAL_PIC_CHARS) {
      attachError(TOTAL_PICS_LIMIT_ERROR);
      setError(TOTAL_PICS_LIMIT_ERROR);
      return;
    }

    const mentionTag = fileId !== null ? pickPictureMention(fileId, targetName) : null;
    const referenceMentionTag = referenceFileId !== null && referencePic
      ? pickPictureMention(referenceFileId, referencePic.file?.name ?? pictureName(referencePic))
      : null;
    const hasReference = referenceFileId !== null || referenceImage !== null;
    const chosenOption = resolveEditModelOption(models, chosenModel);
    const chosenRes = resolution && chosenOption.resolutions.includes(resolution)
      ? resolution
      : null;
    const activeExpand = isExpand ? expandPadding : null;
    const expandNote = wholeNote.trim() || DEFAULT_EXPAND_PROMPT;
    const prepared = prepareDirectImageEdit({
      mentionTag,
      referenceMentionTag,
      hasReference,
      overallNote: isExpand ? expandNote : (hasMarks ? "" : wholeNote),
      history,
      model: chosenModel,
      lockPixels: locked,
      crop,
      expandPadding: activeExpand,
      resolution: chosenRes,
    });
    const mentions = mentionsIn(prepared.userMessage);
    const modelLabel = batchModels
      .map(id => models.find(item => item.id === id)?.label ?? shortModelLabel(id) ?? "Auto model")
      .join(" + ");
    const flightBadge = extraModels.length > 0 ? `${batchModels.length} models` : nextBadge;
    const chips: FlightChip[] = isExpand
      ? [{
          key: "expand",
          label: "Expand",
          colorStroke: null,
          text: expandNote,
        }]
      : (hasMarks
        ? [
            ...history.regions
              .filter(r => r.note.trim().length > 0)
              .map(r => ({
                key: `r:${r.id}`,
                label: isLassoRegion(r) ? `${r.color.label} lasso` : r.color.label,
                colorStroke: r.color.stroke,
                text: r.note.trim(),
              })),
            ...brushColors
              .map(c => ({
                key: `b:${c.id}`,
                label: `${c.label} brush`,
                colorStroke: c.stroke,
                text: (history.brushNotes[c.id] ?? "").trim() || `Edit ${c.label.toLowerCase()} highlight`,
              })),
          ]
        : [{
            key: "whole",
            label: "Whole",
            colorStroke: null,
            text: wholeNote.trim(),
          }]);
    const lockedBoxes = (prepared.editBoxes ?? []).map(box => ({
      left: clampUnit(box.xmin / 1000),
      top: clampUnit(box.ymin / 1000),
      width: clampUnit((box.xmax - box.xmin) / 1000),
      height: clampUnit((box.ymax - box.ymin) / 1000),
    }));
    const lockedPolygons = prepared.editPolygons.map(poly =>
      poly.points.map(pt => [clampUnit(pt.x / 1000), clampUnit(pt.y / 1000)] as const),
    );
    const consumedPrimaryUrl = attachedUrl ?? (isAttachedDraft && attachedAt !== null ? (attached.pics[attachedAt] ?? null) : null);
    const consumedCompanionUrl = companion?.attachedUrl ?? null;

    await launchEditRequest({
      baseFileId: fileId,
      baseImage: cleanUrl,
      guideImage: guideUrl,
      referenceFileId,
      referenceImage,
      userMessage: prepared.userMessage,
      modelPrompt: prepared.modelPrompt,
      chosenModel: prepared.model,
      extraModels,
      batchModels,
      size: prepared.size,
      editBoxes: prepared.editBoxes,
      editPolygons: prepared.editPolygons,
      cropEdit: prepared.cropEdit,
      expandPadding: prepared.expandPadding,
      mentions,
      modelLabel,
      flightBadge,
      scope: effectiveScope,
      lockedBoxes,
      lockedPolygons,
      chips,
      consumedPrimaryUrl,
      consumedCompanionUrl,
      isAttachedDraft,
      savedDraft: { highlights: history, wholeNote, userScope },
    });
  };

  const commitVersionRetry = async (target: ImageIteration, chosenModel: string | null) => {
    if (!group || applying) return;
    setError(null);
    setFailure(null);

    const parent = target.parentKey
      ? group.iterations.find(candidate => candidate.key === target.parentKey) ?? null
      : null;
    if (!parent) {
      setError("Could not find the source picture for this version.");
      return;
    }

    const parentFile = parent.viewerPic.file ?? null;
    const parentFileId = parent.fileId ?? parentFile?.id ?? null;
    let parentBaseImage: string | null = null;
    let parentDataUrl: string | null = null;

    if (parentFileId !== null && parentFile !== null) {
      parentDataUrl = await loadPic(parentFileId, parentFile.mime);
    } else if (!parent.viewerPic.file) {
      parentDataUrl = parent.viewerPic.url;
      if (parentDataUrl.startsWith("data:")) {
        parentBaseImage = parentDataUrl;
      } else {
        const loadedImg = await loadImageElement(parentDataUrl);
        parentBaseImage = loadedImg
          ? shrinkSource(loadedImg, loadedImg.naturalWidth, loadedImg.naturalHeight, 0.9)
          : null;
      }
      if (!parentBaseImage) {
        setError("Could not load the source picture for retry.");
        return;
      }
    }

    const parentName = parentFile?.name ?? parent.name ?? pictureName(parent.viewerPic);
    const parentMentionTag = parentFileId !== null ? pickPictureMention(parentFileId, parentName) : null;
    const initialPlan = prepareIterationRetry(group, target, chosenModel, parentMentionTag, false);
    if (!initialPlan) {
      setError("This version has no edit instructions to retry.");
      return;
    }

    let guideUrl: string | null = null;
    if (initialPlan.guideBoxes.length > 0 && parentDataUrl) {
      const loadedImg = await loadImageElement(parentDataUrl);
      if (loadedImg) {
        guideUrl = renderGuideBoxesOnImage(loadedImg, initialPlan.guideBoxes);
      }
    }

    const prepared = guideUrl
      ? (prepareIterationRetry(group, target, chosenModel, parentMentionTag, true) ?? initialPlan)
      : initialPlan;
    const mentions = mentionsIn(prepared.userMessage);
    const modelOption = models.find(item => item.id === chosenModel);
    const modelLabel = modelOption?.label ?? shortModelLabel(chosenModel) ?? "Auto model";
    const lockedBoxes = prepared.editBoxes.map(box => ({
      left: clampUnit(box.xmin / 1000),
      top: clampUnit(box.ymin / 1000),
      width: clampUnit((box.xmax - box.xmin) / 1000),
      height: clampUnit((box.ymax - box.ymin) / 1000),
    }));
    const lockedPolygons = prepared.editPolygons.map(poly =>
      poly.points.map(pt => [clampUnit(pt.x / 1000), clampUnit(pt.y / 1000)] as const),
    );

    await launchEditRequest({
      baseFileId: parentFileId,
      baseImage: parentFileId === null ? parentBaseImage : null,
      guideImage: guideUrl,
      referenceFileId: null,
      referenceImage: null,
      userMessage: prepared.userMessage,
      modelPrompt: prepared.modelPrompt,
      chosenModel: prepared.model,
      extraModels: [],
      batchModels: [chosenModel],
      size: prepared.size,
      editBoxes: prepared.editBoxes,
      editPolygons: prepared.editPolygons,
      cropEdit: prepared.cropEdit,
      expandPadding: prepared.expandPadding,
      mentions,
      modelLabel,
      flightBadge: nextBadge,
      scope: prepared.scope,
      lockedBoxes,
      lockedPolygons,
      chips: prepared.chips,
      consumedPrimaryUrl: null,
      consumedCompanionUrl: null,
      isAttachedDraft: false,
      savedDraft: { highlights: history, wholeNote, userScope },
    });
  };

  const commitQuickAction = async (action: ImageQuickAction) => {
    if (applying) return;
    setError(null);
    setFailure(null);

    const isMultiBatch = allowMultiCompare && activeCompareModels.length >= 2;
    const chosenModel = isMultiBatch ? activeCompareModels[0] : resolvedModel;
    const extraModels = isMultiBatch ? activeCompareModels.slice(1, MAX_COMPARE_MODELS) : [];
    const batchModels: readonly (string | null)[] = [chosenModel, ...extraModels];
    const chosenOption = resolveEditModelOption(models, chosenModel);
    const fileId = iteration?.fileId ?? picture.file?.id ?? null;
    const targetName = picture.file?.name ?? iteration?.name ?? pictureName(picture);
    const isAttachedDraft = (attachedUrl !== null || attachedAt !== null) && fileId === null;

    let cleanUrl: string | null = null;
    if (fileId === null) {
      cleanUrl = !picture.file && picture.url.startsWith("data:")
        ? picture.url
        : renderCleanPictureFromStage(container.current);
      if (!cleanUrl) {
        setError("Wait for the picture to load before editing.");
        return;
      }
    }

    const referencePic = companion?.picture ?? null;
    const referenceFileId = referencePic?.file?.id ?? null;
    let referenceImage: string | null = null;
    if (referencePic && referenceFileId === null) {
      referenceImage = !referencePic.file && referencePic.url.startsWith("data:")
        ? referencePic.url
        : renderCleanPictureFromStage(companionContainer?.current ?? null);
    }

    const mentionTag = fileId !== null ? pickPictureMention(fileId, targetName) : null;
    const referenceMentionTag = referenceFileId !== null && referencePic
      ? pickPictureMention(referenceFileId, referencePic.file?.name ?? pictureName(referencePic))
      : null;
    const hasReference = referenceFileId !== null || referenceImage !== null;
    const plan = buildQuickActionEdit({
      action,
      history,
      activeModel: chosenOption,
      baseSize,
      chosenModel,
      resolution,
      mentionTag,
      referenceMentionTag,
      hasReference,
    });
    if (!plan.ok) {
      setError(plan.error);
      return;
    }

    if (plan.runHistory !== history) {
      setHistory(plan.runHistory);
    }

    let guideUrl: string | null = null;
    if (action.kind === "marked") {
      guideUrl = renderGuideFromStage(container.current, plan.runHistory);
      if (!guideUrl) {
        setError("Could not capture the marked regions.");
        return;
      }
    }

    if ((cleanUrl?.length ?? 0) + (guideUrl?.length ?? 0) + (referenceImage?.length ?? 0) > MAX_TOTAL_PIC_CHARS) {
      attachError(TOTAL_PICS_LIMIT_ERROR);
      setError(TOTAL_PICS_LIMIT_ERROR);
      return;
    }

    const { prepared } = plan;
    const mentions = mentionsIn(prepared.userMessage);
    const modelLabel = batchModels
      .map(id => models.find(item => item.id === id)?.label ?? shortModelLabel(id) ?? "Auto model")
      .join(" + ");
    const flightBadge = extraModels.length > 0 ? `${batchModels.length} models` : nextBadge;
    const lockedPolygons = prepared.editPolygons.map(poly =>
      poly.points.map(pt => [clampUnit(pt.x / 1000), clampUnit(pt.y / 1000)] as const),
    );
    const consumedPrimaryUrl = attachedUrl ?? (isAttachedDraft && attachedAt !== null ? (attached.pics[attachedAt] ?? null) : null);
    const consumedCompanionUrl = companion?.attachedUrl ?? null;

    await launchEditRequest({
      baseFileId: fileId,
      baseImage: cleanUrl,
      guideImage: guideUrl,
      referenceFileId,
      referenceImage,
      userMessage: prepared.userMessage,
      modelPrompt: prepared.modelPrompt,
      chosenModel: prepared.model,
      extraModels,
      batchModels,
      size: prepared.size,
      editBoxes: prepared.editBoxes,
      editPolygons: prepared.editPolygons,
      cropEdit: prepared.cropEdit,
      expandPadding: prepared.expandPadding,
      mentions,
      modelLabel,
      flightBadge,
      scope: plan.scope,
      lockedBoxes: plan.lockedBoxes,
      lockedPolygons,
      chips: plan.chips,
      consumedPrimaryUrl,
      consumedCompanionUrl,
      isAttachedDraft,
      savedDraft: { highlights: plan.runHistory, wholeNote, userScope },
    });
  };

  const onEnterSubmit = (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      void commit();
    }
  };

  const isSidebar = layout === "sidebar";
  const showSpecPill = Boolean(
    modelConstraint
    && (modelConstraint.frame.kind === "padded" || modelConstraint.frame.kind === "crop" || modelConstraint.frame.kind === "expand"),
  );
  const shortDims = baseSize ? `${baseSize.width} × ${baseSize.height}` : null;

  const helpControl = <div className={`cc-iedit-help-wrap${helpOpen ? " open" : ""}`}>
    <button
      type="button"
      className="cc-iedit-help-btn"
      aria-label="Image editing help"
      aria-expanded={helpOpen}
      onClick={() => setHelpOpen(open => !open)}
    >?</button>
    <div className="cc-iedit-help" role="note">
      <strong>Editing guide</strong>
      <p><b>Mark &amp; describe:</b> Click or drag boxes (or paint with Brush), type what changes for each color, and press Enter.</p>
      <p><b>Whole / Lock rest / Crop:</b> Lock rest keeps outside pixels untouched. Crop zooms into small details. Whole lets the full scene adapt.</p>
      <p><b>Zoom:</b> Hold ⌘ (or Ctrl) and scroll to zoom in or out. Drag with Space or two-finger scroll to pan.</p>
      {dimensions && <p><b>Base size:</b> {dimensions}</p>}
    </div>
  </div>;

  return <div ref={barRootRef} className={`cc-iedit-bar${isSidebar ? " sidebar" : ""}${applying ? " in-flight" : ""}`}>
    {applying && <div className="cc-iedit-hairline" aria-hidden="true" />}
    <div className="cc-iedit-meta" inert={applying}>
      {isSidebar && <div className="cc-iedit-side-row">
        <span className="cc-iedit-side-lbl">Model</span>
        <span className="cc-iedit-side-right">
          {hasMarks && <span className="cc-iedit-count" title={dimensions ? `Base ${dimensions}` : undefined}>
            {`${markCount}/${MAX_EDIT_BOXES}`}
          </span>}
          {!hasMarks && shortDims && <span className="cc-iedit-side-dim" title={`Base ${dimensions}`}>{shortDims}</span>}
          {helpControl}
        </span>
      </div>}

      <ModelPicker
        pillId="imageEditModel"
        images={models}
        mediaPrices={mediaPrices}
        modelOverride={retryTarget ? retryTarget.model : resolvedModel}
        setModelPick={next => {
          setSelectedModel(next);
          setCompareModels(next ? [next] : []);
        }}
        compareModels={allowMultiCompare && !retryTarget ? activeCompareModels : undefined}
        setCompareModels={allowMultiCompare && !retryTarget ? (next => {
          const capped = next.slice(0, MAX_COMPARE_MODELS);
          setCompareModels(capped);
          setSelectedModel(capped[0] ?? null);
        }) : undefined}
        openRequest={retryOpenSeq}
        dialogLabel={retryTarget ? `Retry ${retryTarget.badge} with model` : undefined}
        searchPlaceholder={retryTarget ? `Retry ${retryTarget.badge} with model…` : undefined}
        onPickForRetry={retryTarget ? (picked => {
          const target = retryTarget;
          onClearRetryTarget?.();
          setSelectedModel(picked);
          setCompareModels(picked ? [picked] : []);
          void commitVersionRetry(target, picked);
        }) : undefined}
        onCancelRetry={retryTarget ? onClearRetryTarget : undefined}
      />

      {isSidebar && <span className="cc-iedit-side-lbl">Area</span>}
      <div className="cc-iedit-seg" role="group" aria-label="Edit area">
        {SCOPE_OPTIONS.map(opt => {
          const disabled = opt.needsMarks && !hasMarks;
          const active = effectiveScope === opt.id;
          return <span key={opt.id} className="cc-iedit-seg-wrap">
            <button
              type="button"
              className="cc-iedit-seg-btn"
              aria-pressed={active}
              disabled={disabled}
              onClick={() => {
                if (opt.id === "expand" && !hasExpandPadding(expandPadding)) {
                  setExpandPadding(computeExpandPaddingForPreset("+25%", baseSize));
                }
                setUserScope(opt.id);
              }}
            >{opt.label}</button>
            <span className="cc-iedit-tip" role="tooltip">
              <strong>{opt.title}</strong>
              <span>{opt.detail}</span>
              {disabled && <em>Mark a box or brush stroke on the picture first.</em>}
            </span>
          </span>;
        })}
      </div>

      {isSidebar && <span className="cc-iedit-side-lbl">Resolution</span>}
      <div className="cc-iedit-seg res" role="group" aria-label="Output resolution">
        <span className="cc-iedit-seg-wrap">
          <button
            type="button"
            className="cc-iedit-seg-btn"
            aria-pressed={size === null}
            onClick={() => setResolution(null)}
          >Auto</button>
          <span className="cc-iedit-tip" role="tooltip">
            <strong>{SIZE_HELP.auto.title}</strong>
            <span>{SIZE_HELP.auto.detail}</span>
            {dimensions && <em>{`Base picture: ${dimensions}.`}</em>}
          </span>
        </span>
        {sizes.map(item => {
          const label = item === "1024x1024" ? "1024" : item;
          const help = SIZE_HELP[item];
          const tierSupported = supportedSizes.includes(item);
          return <span key={item} className="cc-iedit-seg-wrap">
            <button
              type="button"
              className="cc-iedit-seg-btn"
              aria-pressed={size === item}
              disabled={!tierSupported}
              onClick={() => setResolution(item)}
            >{label}</button>
            <span className="cc-iedit-tip" role="tooltip">
              <strong>{help.title}</strong>
              <span>{autoSize
                ? "This model chooses its output resolution automatically."
                : (!tierSupported
                  ? `${activeModelOption.label} supports ${supportedSizes.join(", ")}.`
                  : help.detail)}</span>
            </span>
          </span>;
        })}
      </div>

      {showSpecPill && modelConstraint && <span className="cc-iedit-seg-wrap cc-iedit-mspec-wrap">
        <span className={`cc-iedit-mspec ${modelConstraint.frame.kind}`} data-model-spec={modelConstraint.frame.kind}>
          {modelConstraint.frame.badge}
        </span>
        <span className="cc-iedit-tip" role="tooltip">
          <strong>{`${activeModelOption.label} input format`}</strong>
          <span>{modelConstraint.frame.detail}</span>
          <em>{`Crop tiles: ${activeModelOption.cropTiers.join(" / ")} px · up to ${activeModelOption.maxImages} ref${activeModelOption.maxImages === 1 ? "" : "s"}.`}</em>
        </span>
      </span>}

      {!isSidebar && hasMarks && <span className="cc-iedit-count" title={dimensions ? `Base ${dimensions}` : undefined}>
        {`${markCount}/${MAX_EDIT_BOXES}`}
      </span>}

      {!isSidebar && helpControl}
    </div>

    {(limitError ?? error ?? failure?.message) && <div className="cc-iedit-err" role="alert">
      <span>{limitError ?? error ?? failure?.message}</span>
      {failure && retryModels.length > 0 && <div className="cc-iedit-retry-row">
        <span className="cc-iedit-retry-label">Retry with:</span>
        {retryModels.map(opt => <button
          key={opt.id}
          type="button"
          className="cc-iedit-retry"
          disabled={applying}
          onClick={() => {
            setSelectedModel(opt.id);
            void commit(opt.id);
          }}
        >{`Try ${opt.label} (${opt.service})`}</button>)}
      </div>}
    </div>}

    {!applying && effectiveScope !== "expand" && <ImageQuickActions
      hasMarks={hasMarks}
      disabled={hasMarks && editBoxes.length > MAX_EDIT_BOXES}
      onSelect={action => void commitQuickAction(action)}
    />}

    {applying && flightState ? <div className="cc-iedit-inflight">
      <div className="cc-iedit-flight-chips" aria-label="Active modifications">
        {flightState.chips.map(chip => <span key={chip.key} className="cc-iedit-flight-chip">
          {chip.colorStroke && <i style={{ background: chip.colorStroke }} aria-hidden="true" />}
          <b>{chip.label}</b>
          <span>{chip.text}</span>
        </span>)}
      </div>
      <time className="cc-iedit-timer">{elapsed}</time>
      <button
        type="button"
        className="cc-beside-act warn cc-iedit-cancel-btn"
        aria-label="Cancel image edit"
        title="Cancel edit"
        onClick={flightState.cancel}
      ><StopSquareIcon /></button>
    </div> : (hasMarks && !isExpand) ? <div className="cc-iedit-foot">
      <div className="cc-iedit-regions" role="list" aria-label="Marked region edits">
        {history.regions.map(region => {
          const lasso = isLassoRegion(region);
          const shapeWord = lasso ? "lasso" : "box";
          return <div key={region.id} className="cc-iedit-region-row" role="listitem">
            <button
              type="button"
              className="cc-iedit-color-chip"
              style={{ background: region.color.stroke }}
              aria-label={`Change ${region.color.label.toLowerCase()} ${shapeWord} color`}
              title={`Click to cycle ${shapeWord} color`}
              onClick={() => setHistory(prev => updateColorRegion(prev, region.id, { color: cycleRegionColor(region.color) }, true))}
            >{lasso ? `${region.color.label} lasso` : region.color.label}</button>
            <input
              ref={el => {
                if (el) regionInputs.current.set(region.id, el);
                else regionInputs.current.delete(region.id);
              }}
              type="text"
              className="cc-iedit-region-input"
              aria-label={`${region.color.label} ${shapeWord} modification`}
              placeholder={`What should change in the ${region.color.label.toLowerCase()} ${shapeWord}?`}
              value={region.note}
              onChange={e => {
                const val = e.currentTarget.value;
                setHistory(prev => updateColorRegion(prev, region.id, { note: val }));
              }}
              onKeyDown={onEnterSubmit}
            />
            <button
              type="button"
              className="cc-iedit-region-del"
              aria-label={`Remove ${region.color.label.toLowerCase()} ${shapeWord}`}
              title="Remove region"
              onClick={() => setHistory(prev => removeColorRegion(prev, region.id))}
            ><Icon name="x" size={11} /></button>
          </div>;
        })}
        {brushColors.map(color => <div key={`brush:${color.id}`} className="cc-iedit-region-row" role="listitem">
          <span className="cc-iedit-color-chip static" style={{ background: color.stroke }}>{`${color.label} brush`}</span>
          <input
            ref={el => {
              if (el) brushInputs.current.set(color.id, el);
              else brushInputs.current.delete(color.id);
            }}
            type="text"
            className="cc-iedit-region-input"
            aria-label={`${color.label} highlight modification`}
            placeholder={`What should change in the ${color.label.toLowerCase()} highlight?`}
            value={history.brushNotes[color.id] ?? ""}
            onChange={e => {
              const val = e.currentTarget.value;
              setHistory(prev => updateBrushNote(prev, color.id, val));
            }}
            onKeyDown={onEnterSubmit}
          />
          <button
            type="button"
            className="cc-iedit-region-del"
            aria-label={`Remove ${color.label.toLowerCase()} highlight`}
            title="Remove highlight"
            onClick={() => setHistory(prev => removeBrushColor(prev, color.id))}
          ><Icon name="x" size={11} /></button>
        </div>)}
      </div>
      <button
        type="button"
        className="dbtn pri cc-iedit-apply"
        aria-label="Apply edit"
        title="Apply edit (Enter)"
        disabled={!canSubmit || tooManyBoxes || applying}
        onClick={() => void commit()}
      >{applying ? <span className="cc-iedit-orbit sm" aria-hidden="true" /> : <Icon name="send" size={15} />}</button>
    </div> : <div className={`cc-iedit-row${isSidebar ? " sidebar" : ""}`}>
      {isSidebar ? <textarea
        ref={wholeInputRef as RefObject<HTMLTextAreaElement | null>}
        rows={2}
        className="cc-iedit-input"
        aria-label="Describe image modification"
        placeholder={isExpand
          ? "Describe expanded margins, or press Enter…"
          : (companion
            ? "Mark on picture or describe edit (can reference Image 2)…"
            : "Mark on picture or describe edit…")}
        value={wholeNote}
        disabled={applying}
        onChange={e => setWholeNote(e.currentTarget.value)}
        onKeyDown={onEnterSubmit}
      /> : <input
        ref={wholeInputRef as RefObject<HTMLInputElement | null>}
        type="text"
        className="cc-iedit-input"
        aria-label="Describe image modification"
        placeholder={isExpand
          ? "Optional: describe what appears in the expanded margins (or press Enter to extend naturally)…"
          : (companion
            ? "Mark a box or describe how to edit Image 1 (you can reference Image 2)…"
            : "Click or drag on the picture to mark a box, or describe a whole-image change…")}
        value={wholeNote}
        disabled={applying}
        onChange={e => setWholeNote(e.currentTarget.value)}
        onKeyDown={onEnterSubmit}
      />}
      <button
        type="button"
        className="dbtn pri cc-iedit-apply"
        aria-label="Apply edit"
        title="Apply edit (Enter)"
        disabled={!canSubmit || tooManyBoxes || applying}
        onClick={() => void commit()}
      >{applying ? <span className="cc-iedit-orbit sm" aria-hidden="true" /> : <Icon name="send" size={15} />}</button>
    </div>}
  </div>;
}

// ---------- Iterations filmstrip & comparison ----------

function compactIterationSummary(summary: string): string {
  const clean = summary.trim();
  if (!clean) return "";
  const firstClause = clean.split(/(?:\.\s+|\n+|;\s+)/)[0]?.trim().replace(/\.$/, "") ?? clean;
  if (firstClause.length <= 54) return firstClause;
  return `${firstClause.slice(0, 53).trimEnd()}…`;
}

export function IterationsStrip({
  layout = "bottom",
  group,
  at,
  comparing,
  setComparing,
  compareTarget,
  sideBySide = false,
  onToggleSideBySide,
  multiCompareCount = 0,
  multiComparing = false,
  onToggleMultiCompare,
  flight = null,
  onSelect,
  onRequestRetry,
  onReuseIteration,
}: {
  layout?: "bottom" | "sidebar";
  group: IterationGroup;
  at: number;
  comparing: boolean;
  setComparing(on: boolean): void;
  compareTarget: ImageIteration | null;
  sideBySide?: boolean;
  onToggleSideBySide?: () => void;
  multiCompareCount?: number;
  multiComparing?: boolean;
  onToggleMultiCompare?: () => void;
  flight?: EditFlightState | null;
  onSelect(index: number): void;
  onRequestRetry?: (item: ImageIteration) => void;
  onReuseIteration?: (item: ImageIteration) => void;
}) {
  const isSidebar = layout === "sidebar";
  const { starred, hidden, toggleStarVersion, hideVersion, unhideGroupVersions: unhideVersions } = useIterationPrefs(group);
  const { visible, hiddenKeys } = useMemo(() => visibleGroupIterations(group, hidden), [group, hidden]);
  const active = group.iterations[at] ?? group.iterations[0];
  const activeParentBadge = branchParentBadge(group, at);
  const activeParent = active.parentKey
    ? (group.iterations.find(item => item.key === active.parentKey) ?? null)
    : null;
  const activeDraft = useMemo(() => reconstructIterationDraft(active), [active]);
  const modelLabel = shortModelLabel(active.model);
  const summary = active.prompt ? summarizeEditPrompt(active.prompt) : "";
  const shortSummary = useMemo(() => compactIterationSummary(summary), [summary]);
  const usage = useMemo(() => formatImageUsage(active, false), [active]);
  const elapsed = useFlightElapsed(flight?.startedAt ?? null);

  const handleHide = (item: ImageIteration, index: number) => {
    if (!hideVersion(item.key, group)) return;
    if (index === at) {
      const remaining = visible.filter(entry => entry.item.key !== item.key);
      const nextEntry = remaining.find(entry => entry.index > index)
        ?? [...remaining].reverse().find(entry => entry.index < index)
        ?? null;
      if (nextEntry) onSelect(nextEntry.index);
    }
  };

  const compareButtons = <>
    {onReuseIteration && activeDraft && <button
      type="button"
      className="cc-beside-act cc-iters-reuse"
      aria-label="Reuse marks and prompt"
      disabled={flight !== null}
      title={activeParent
        ? `Reuse ${active.badge} marks and prompt on ${activeParent.badge}`
        : `Reuse ${active.badge} marks and prompt`}
      onClick={() => onReuseIteration(active)}
    ><ReuseMarksIcon /></button>}
    {onToggleMultiCompare && multiCompareCount >= 2 && <button
      type="button"
      className="cc-beside-act cc-iters-cmp"
      data-studio="multi-toggle"
      aria-label={`Compare ${multiCompareCount} models`}
      aria-pressed={multiComparing}
      disabled={flight !== null}
      title={multiComparing
        ? "Return to single-stage editor"
        : `Compare ${multiCompareCount} sibling versions side by side`}
      onClick={onToggleMultiCompare}
    ><MultiCompareIcon /></button>}
    {compareTarget && <button
      type="button"
      className="cc-beside-act cc-iters-cmp"
      aria-label={`Compare with ${compareTarget.badge}`}
      aria-pressed={comparing}
      disabled={flight !== null}
      title={comparing ? `Exit before/after wipe (${compareTarget.badge})` : `Compare with ${compareTarget.badge} (hold \\ to peek)`}
      onClick={() => setComparing(!comparing)}
    ><CompareSplitIcon /></button>}
    {isSidebar && onToggleSideBySide && (compareTarget !== null || sideBySide) && <button
      type="button"
      className="cc-beside-act cc-iters-cmp"
      aria-label="1:1 side-by-side compare"
      aria-pressed={sideBySide}
      disabled={flight !== null}
      title={sideBySide ? "Exit 1:1 side-by-side compare" : "1:1 side-by-side compare"}
      onClick={onToggleSideBySide}
    ><SideBySideIcon /></button>}
  </>;

  return <div className={`cc-iters${isSidebar ? " sidebar" : ""}`} aria-label="Image iterations">
    {isSidebar && <div className="cc-iters-side-head">
      <span className="cc-iters-side-title">
        <span>Versions</span>
        <small>{visible.length}</small>
      </span>
      <span className="cc-iters-side-acts">{compareButtons}</span>
    </div>}

    <div className="cc-iters-info">
      <span className="cc-iters-prompt" title={summary || active.name}>
        <b>{active.badge}</b>
        {activeParentBadge && <span className="cc-iter-parent inline">{`from ${activeParentBadge}`}</span>}
        {shortSummary ? ` · ${shortSummary}` : (active.step > 0 ? ` · ${active.name}` : "")}
      </span>
      <span className="cc-iters-right">
        {!isSidebar && modelLabel && <small className="cc-iters-model">{modelLabel}</small>}
        {usage && <small className="cc-iters-usage" title={usage.title}>
          {isSidebar
            ? (usage.costText ?? usage.tokensText)
            : [usage.tokensText, usage.costText].filter(Boolean).join(" · ")}
        </small>}
        {!isSidebar && compareButtons}
      </span>
    </div>
    <div className="cc-iters-track" role="tablist" aria-label="Versions">
      {visible.map(({ item, index }) => <IterationTile
        key={item.key}
        layout={layout}
        group={group}
        item={item}
        index={index}
        active={index === at && flight === null}
        starred={starred.has(item.key)}
        canHide={canHideVersion(group, item, hidden)}
        disabled={flight !== null}
        onClick={() => onSelect(index)}
        onToggleStar={() => { toggleStarVersion(item.key); }}
        onHide={() => handleHide(item, index)}
        onRequestRetry={onRequestRetry}
        onReuseIteration={onReuseIteration}
      />)}
      {flight && <div
        className={`cc-iter-tile pending${isSidebar ? " row" : ""}`}
        role="status"
        aria-label={`Generating ${flight.nextBadge}`}
      >
        <span className="cc-iter-pending-shimmer" aria-hidden="true" />
        {isSidebar ? <>
          <span className="cc-iter-row-thumb pending"><span className="cc-iedit-orbit sm" aria-hidden="true" /></span>
          <span className="cc-iter-row-copy">
            <span className="cc-iter-row-top"><b>{flight.nextBadge}</b></span>
            <span className="cc-iter-row-sub">{`${flight.modelLabel} · ${elapsed}`}</span>
          </span>
        </> : <>
          <span className="cc-iedit-orbit sm" aria-hidden="true" />
          <span className="cc-iter-badge">{`${flight.nextBadge} · ${elapsed}`}</span>
        </>}
      </div>}
      {hiddenKeys.length > 0 && <button
        type="button"
        className="cc-iter-unhide"
        disabled={flight !== null}
        aria-label={`Show ${hiddenKeys.length} hidden ${hiddenKeys.length === 1 ? "version" : "versions"}`}
        title="Restore hidden versions"
        onClick={() => unhideVersions(hiddenKeys)}
      >{`${hiddenKeys.length} hidden · Show`}</button>}
    </div>
  </div>;
}

function IterationTile({
  layout = "bottom",
  group,
  item,
  index,
  active,
  starred = false,
  canHide = false,
  disabled = false,
  onClick,
  onToggleStar,
  onHide,
  onRequestRetry,
  onReuseIteration,
}: {
  layout?: "bottom" | "sidebar";
  group: IterationGroup;
  item: ImageIteration;
  index: number;
  active: boolean;
  starred?: boolean;
  canHide?: boolean;
  disabled?: boolean;
  onClick(): void;
  onToggleStar(): void;
  onHide(): void;
  onRequestRetry?: (item: ImageIteration) => void;
  onReuseIteration?: (item: ImageIteration) => void;
}) {
  const file = item.viewerPic.file;
  const [src, setSrc] = useState<string | null>(file ? null : item.viewerPic.url);

  useEffect(() => {
    if (!file) {
      setSrc(item.viewerPic.url);
      return;
    }

    let alive = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    const attempt = (retriesLeft: number) => {
      void loadPicThumb(file.id, file.mime).then(url => {
        if (!alive) return;
        if (url || isPicGone(file.id) || retriesLeft <= 0) {
          setSrc(url);
        } else {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1200);
        }
      });
    };

    attempt(2);
    return () => {
      alive = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [file?.id, file?.mime, file ? "" : item.viewerPic.url]);

  const isSidebar = layout === "sidebar";
  const parentBadge = branchParentBadge(group, index);
  const tileSummary = item.prompt ? summarizeEditPrompt(item.prompt) : "";
  const compactTileSummary = useMemo(() => compactIterationSummary(tileSummary), [tileSummary]);
  const itemModelLabel = shortModelLabel(item.model);
  const tileUsage = useMemo(() => formatImageUsage(item, true), [item]);
  const badgeExtra = tileUsage?.costText ?? tileUsage?.tokensText ?? null;
  const headLabel = parentBadge ? `${item.badge} (from ${parentBadge})` : item.badge;
  const titleParts = [
    tileSummary ? `${headLabel}: ${tileSummary}` : headLabel,
    itemModelLabel ?? "",
    tileUsage?.title ?? "",
  ].filter(Boolean);

  const reusable = Boolean(onReuseIteration) && !disabled && reconstructIterationDraft(item) !== null;
  const retryable = Boolean(onRequestRetry) && !disabled && canRetryIteration(group, item);

  const onTileContextMenu = (event: ReactMouseEvent) => {
    if (MOBILE) return;
    const items: MenuItem[] = [];
    if (reusable && onReuseIteration) {
      items.push({
        label: "Reuse marks and prompt",
        on: () => onReuseIteration(item),
      });
    }
    if (retryable && onRequestRetry) {
      items.push({
        label: "Retry with another model…",
        on: () => {
          onClick();
          onRequestRetry(item);
        },
      });
    }
    if (!disabled) {
      items.push({
        label: starred ? "Unstar version" : "Star version",
        on: onToggleStar,
      });
    }
    if (canHide && !disabled) {
      items.push({
        label: "Hide version",
        on: onHide,
      });
    }
    items.push({
      label: "Open in side panel",
      on: () => openPictureInSidePanel(group.iterations.map(it => it.viewerPic), index, false),
    });
    if (item.viewerPic.file || item.viewerPic.saves) {
      items.push({
        label: "Copy picture",
        on: () => { if (item.viewerPic.file) void copyPic(item.viewerPic.file); else void copyUrl(item.viewerPic.url); },
      });
      items.push({
        label: "Save to Downloads",
        on: () => { if (item.viewerPic.file) void savePic(item.viewerPic.file); else void saveUrl(item.viewerPic.url, item.viewerPic.name || "image"); },
      });
    }
    openMenu(event.nativeEvent, item.badge, items);
  };

  const rowSubtitle = item.step === 0
    ? "Source photo"
    : [compactTileSummary, itemModelLabel].filter(Boolean).join(" · ") || item.name;

  return <div
    className={`cc-iter-tile${isSidebar ? " row" : ""}${active ? " active" : ""}${starred ? " starred" : ""}${disabled ? " disabled" : ""}`}
    title={titleParts.join(" · ")}
    onContextMenu={onTileContextMenu}
  >
    <button
      type="button"
      role="tab"
      aria-selected={active}
      disabled={disabled}
      className="cc-iter-main"
      onClick={onClick}
    >
      {isSidebar ? <>
        <span className="cc-iter-row-thumb">
          {src ? <img src={src} alt={item.badge} decoding="async" /> : <span className="cc-iter-wait" />}
        </span>
        <span className="cc-iter-row-copy">
          <span className="cc-iter-row-top">
            <b>{item.badge}</b>
            {parentBadge && <span className="cc-iter-parent row">{`from ${parentBadge}`}</span>}
          </span>
          <span className="cc-iter-row-sub">{rowSubtitle}</span>
        </span>
        {badgeExtra && <span className="cc-iter-row-cost">{badgeExtra}</span>}
      </> : <>
        {src ? <img src={src} alt={item.badge} decoding="async" /> : <span className="cc-iter-wait" />}
        <span className="cc-iter-badge">{item.badge}{badgeExtra && ` · ${badgeExtra}`}</span>
        {parentBadge && <span className="cc-iter-parent">{`from ${parentBadge}`}</span>}
      </>}
    </button>
    <span className="cc-iter-acts">
      <button
        type="button"
        className={`cc-iter-star${starred ? " on" : ""}`}
        aria-label={starred ? `Unstar ${item.badge}` : `Star ${item.badge}`}
        aria-pressed={starred}
        disabled={disabled}
        title={starred ? "Unstar version" : "Star version"}
        onClick={event => {
          event.stopPropagation();
          onToggleStar();
        }}
      >★</button>
      {canHide && <button
        type="button"
        className="cc-iter-hide"
        aria-label={`Hide ${item.badge}`}
        disabled={disabled}
        title="Hide version"
        onClick={event => {
          event.stopPropagation();
          onHide();
        }}
      >×</button>}
    </span>
  </div>;
}

// ---------- Read-only used edit regions overlay (`edit_boxes` / `edit_polygons`) ----------

function ImageUsedRegionsOverlay({
  container,
  iteration,
  canAdjust,
  onAdjust,
  onHide,
}: {
  container: RefObject<HTMLDivElement | null>;
  iteration: ImageIteration;
  canAdjust: boolean;
  onAdjust(target: ImageIteration): void;
  onHide?: () => void;
}) {
  const layer = useRef<HTMLDivElement>(null);
  const [imgRect, setImgRect] = useState<Rect | null>(null);
  const [layerSize, setLayerSize] = useState<{ width: number; height: number } | null>(null);

  useEffect(() => {
    const host = container.current;
    const overlay = layer.current;
    if (!host || !overlay) return;

    let observedImg: HTMLImageElement | null = null;
    const ro = new ResizeObserver(() => measure());
    const syncObservedImg = (next: HTMLImageElement | null) => {
      if (next === observedImg) return;
      if (observedImg) ro.unobserve(observedImg);
      observedImg = next;
      if (observedImg) ro.observe(observedImg);
    };

    const measure = () => {
      const img = stageImageElement(host);
      syncObservedImg(img);
      const layerBox = overlay.getBoundingClientRect();
      setLayerSize(
        layerBox.width > 0 && layerBox.height > 0
          ? { width: layerBox.width, height: layerBox.height }
          : null,
      );
      if (!img || !img.complete || !img.naturalWidth || !img.naturalHeight || layerBox.width <= 0 || layerBox.height <= 0) {
        setImgRect(null);
        return;
      }

      const box = img.getBoundingClientRect();
      const fitted = imageContainBox(box.width, box.height, img.naturalWidth, img.naturalHeight);
      if (!fitted) {
        setImgRect(null);
        return;
      }

      setImgRect({
        left: box.left - layerBox.left + fitted.left,
        top: box.top - layerBox.top + fitted.top,
        width: fitted.width,
        height: fitted.height,
      });
    };

    measure();
    ro.observe(overlay);
    host.addEventListener("load", measure, true);
    host.addEventListener("thingy:zoom", measure);

    const mo = new MutationObserver(measure);
    mo.observe(host, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });

    return () => {
      ro.disconnect();
      mo.disconnect();
      host.removeEventListener("load", measure, true);
      host.removeEventListener("thingy:zoom", measure);
    };
  }, [container]);

  const anchorBounds = useMemo(() => {
    const firstBox = iteration.editBoxes[0];
    if (firstBox) {
      return {
        left: clampUnit(firstBox.xmin / 1000),
        top: clampUnit(firstBox.ymin / 1000),
        width: clampUnit((firstBox.xmax - firstBox.xmin) / 1000),
        height: clampUnit((firstBox.ymax - firstBox.ymin) / 1000),
      };
    }
    const firstPoly = iteration.editPolygons[0];
    if (firstPoly && firstPoly.points.length > 0) {
      let minU = 1, minV = 1, maxU = 0, maxV = 0;
      for (const pt of firstPoly.points) {
        const u = clampUnit(pt.x / 1000);
        const v = clampUnit(pt.y / 1000);
        if (u < minU) minU = u;
        if (v < minV) minV = v;
        if (u > maxU) maxU = u;
        if (v > maxV) maxV = v;
      }
      return {
        left: minU,
        top: minV,
        width: Math.max(0.01, maxU - minU),
        height: Math.max(0.01, maxV - minV),
      };
    }
    return null;
  }, [iteration.editBoxes, iteration.editPolygons]);

  const pillPos = useMemo(() => {
    if (!imgRect || !anchorBounds) return null;
    const targetLeft = imgRect.left + anchorBounds.left * imgRect.width;
    const targetTop = imgRect.top + anchorBounds.top * imgRect.height;
    const targetBottom = targetTop + anchorBounds.height * imgRect.height;
    const maxW = layerSize?.width ?? (imgRect.left * 2 + imgRect.width);
    const maxH = layerSize?.height ?? (imgRect.top * 2 + imgRect.height);
    const left = Math.max(8, Math.min(Math.max(8, maxW - 176), targetLeft));
    const top = targetBottom + 32 <= maxH - 36
      ? targetBottom + 6
      : (targetTop >= 72 ? targetTop - 28 : Math.max(46, targetTop + 6));
    return { left, top };
  }, [imgRect, anchorBounds, layerSize]);

  return <div ref={layer} className="cc-used-regions" aria-label="Edited area">
    {imgRect && iteration.editBoxes.map((box, idx) => <div
      key={`used-box:${idx}`}
      className="cc-used-box"
      data-studio="used-box"
      data-box={`${box.ymin},${box.xmin},${box.ymax},${box.xmax}`}
      style={{
        left: imgRect.left + (box.xmin / 1000) * imgRect.width,
        top: imgRect.top + (box.ymin / 1000) * imgRect.height,
        width: Math.max(4, ((box.xmax - box.xmin) / 1000) * imgRect.width),
        height: Math.max(4, ((box.ymax - box.ymin) / 1000) * imgRect.height),
      }}
    />)}
    {imgRect && iteration.editPolygons.length > 0 && <svg
      className="cc-used-poly-svg"
      aria-hidden="true"
      viewBox={`0 0 ${Math.max(1, imgRect.width)} ${Math.max(1, imgRect.height)}`}
      style={{
        left: imgRect.left,
        top: imgRect.top,
        width: imgRect.width,
        height: imgRect.height,
      }}
    >
      {iteration.editPolygons.map((poly, idx) => <polygon
        key={`used-poly:${idx}`}
        className="cc-used-poly"
        data-studio="used-polygon"
        points={poly.points.map(pt => `${(pt.x / 1000) * imgRect.width},${(pt.y / 1000) * imgRect.height}`).join(" ")}
      />)}
    </svg>}
    {pillPos && <div
      className="cc-used-pill"
      style={{ left: pillPos.left, top: pillPos.top }}
    >
      <span className="cc-used-label">{iteration.cropEdit ? "Crop area" : "Edited area"}</span>
      {canAdjust && <button
        type="button"
        className="cc-used-adjust"
        data-studio="adjust-used-box"
        title="Reload this area on the source picture to adjust and re-run"
        onPointerDown={event => event.stopPropagation()}
        onClick={event => {
          event.stopPropagation();
          onAdjust(iteration);
        }}
      >Adjust</button>}
      {onHide && <button
        type="button"
        className="cc-used-hide"
        data-studio="hide-used-box"
        aria-label="Hide edit area"
        title="Hide edit area (H)"
        onPointerDown={event => event.stopPropagation()}
        onClick={event => {
          event.stopPropagation();
          onHide();
        }}
      >×</button>}
    </div>}
  </div>;
}

function StudioAlbumThumb({
  picture,
  badge,
  runningBadge,
  justFinished,
  index,
  total,
  active,
  disabled,
  onClick,
}: {
  picture: ViewerPic;
  badge: string | null;
  runningBadge: string | null;
  justFinished: boolean;
  index: number;
  total: number;
  active: boolean;
  disabled: boolean;
  onClick(): void;
}) {
  const file = picture.file;
  const [src, setSrc] = useState<string | null>(file ? null : picture.url);

  useEffect(() => {
    if (!file) {
      setSrc(picture.url);
      return;
    }
    let alive = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    const attempt = (retriesLeft: number) => {
      void loadPicThumb(file.id, file.mime).then(url => {
        if (!alive) return;
        if (url || isPicGone(file.id) || retriesLeft <= 0) {
          setSrc(url);
        } else {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1200);
        }
      });
    };

    attempt(2);
    return () => {
      alive = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [file?.id, file?.mime, file ? "" : picture.url]);

  return <button
    type="button"
    className={`cc-studio-album-thumb${active ? " active" : ""}${runningBadge ? " running" : ""}${justFinished ? " done" : ""}`}
    data-studio="album-item"
    data-album-slot={index}
    data-running={runningBadge ? "1" : undefined}
    aria-label={runningBadge ? `Photo ${index + 1} of ${total} (generating ${runningBadge})` : `Photo ${index + 1} of ${total}`}
    aria-current={active ? "true" : undefined}
    disabled={disabled}
    title={runningBadge
      ? `${pictureName(picture)} · Generating ${runningBadge}`
      : `${pictureName(picture)} (← / → to switch)`}
    onClick={onClick}
  >
    {src ? <img src={src} alt="" /> : <span className="cc-iter-wait" />}
    {runningBadge
      ? <span className="cc-studio-album-badge running"><span className="cc-iedit-orbit xs" aria-hidden="true" /><span>{runningBadge}</span></span>
      : (badge && <span className={`cc-studio-album-badge${justFinished ? " done" : ""}`}>{justFinished ? `✓ ${badge}` : badge}</span>)}
  </button>;
}

function StudioAlbumBar({
  studioKey,
  album,
  groups,
  onSelectSlot,
}: {
  studioKey: number;
  album: StudioAlbumState;
  groups: readonly IterationGroup[];
  onSelectSlot(index: number): void;
}) {
  const [zipping, setZipping] = useState(false);
  const flightsMap = useStore(studioFlights, state => state.flights);
  const outcomesMap = useStore(studioFlights, state => state.outcomes);
  const [nowTick, setNowTick] = useState(() => Date.now());

  const hasRecentDone = useMemo(() => {
    const cutoff = nowTick - 3200;
    for (let i = 0; i < album.items.length; i++) {
      const outcome = outcomesMap[`album:${studioKey}:${i}`];
      if (outcome && outcome.badge && outcome.completedAt >= cutoff) return true;
    }
    return false;
  }, [album.items.length, outcomesMap, studioKey, nowTick]);

  useEffect(() => {
    if (!hasRecentDone) return;
    const timer = setTimeout(() => setNowTick(Date.now()), 850);
    return () => clearTimeout(timer);
  }, [hasRecentDone, outcomesMap]);

  const resolvedSlots = useMemo(
    () => album.items.map((_, idx) => resolveAlbumSlotTarget(groups, album.items, idx, true)),
    [groups, album.items],
  );

  const onDownloadZip = () => {
    if (zipping) return;
    setZipping(true);
    void savePicturesZip(resolvedSlots.map(slot => slot.latestPic)).finally(() => {
      setZipping(false);
    });
  };

  return <div className="cc-studio-album" data-studio="album-bar" role="navigation" aria-label="Album photos">
    <div className="cc-studio-album-step">
      <button
        type="button"
        className="cc-beside-act"
        data-studio="album-prev"
        aria-label="Previous album photo"
        title="Previous photo (←)"
        disabled={album.index <= 0}
        onClick={() => onSelectSlot(album.index - 1)}
      ><BackArrowIcon /></button>
      <span className="cc-studio-album-pos" title="Use Left and Right arrow keys to switch photos">{`Photo ${album.index + 1} of ${album.items.length}`}</span>
      <button
        type="button"
        className="cc-beside-act"
        data-studio="album-next"
        aria-label="Next album photo"
        title="Next photo (→)"
        disabled={album.index >= album.items.length - 1}
        onClick={() => onSelectSlot(album.index + 1)}
      ><NextArrowIcon /></button>
    </div>

    <div className="cc-studio-album-strip">
      {resolvedSlots.map((slot, idx) => {
        const slotTargetKey = `album:${studioKey}:${idx}`;
        const slotFlight = flightsMap[slotTargetKey] ?? null;
        const slotOutcome = outcomesMap[slotTargetKey] ?? null;
        const justFinished = Boolean(
          !slotFlight
          && slotOutcome?.badge
          && (Date.now() - slotOutcome.completedAt) < 3200,
        );
        return <StudioAlbumThumb
          key={idx}
          picture={slot.latestPic}
          badge={slot.badge}
          runningBadge={slotFlight ? slotFlight.nextBadge : null}
          justFinished={justFinished}
          index={idx}
          total={album.items.length}
          active={idx === album.index}
          disabled={false}
          onClick={() => onSelectSlot(idx)}
        />;
      })}
    </div>

    <button
      type="button"
      className="cc-studio-album-zip"
      data-studio="album-zip"
      aria-label="Download ZIP"
      title="Download latest version of all album photos as a ZIP archive"
      disabled={zipping}
      onClick={onDownloadZip}
    >
      <Icon name="save" size={13} />
      <span>{zipping ? "Saving…" : "Download ZIP"}</span>
    </button>
  </div>;
}

function StudioFlightQueueRow({
  flight,
  active,
  onJump,
}: {
  flight: ActiveStudioFlight;
  active: boolean;
  onJump(): void;
}) {
  const elapsed = useFlightElapsed(flight.startedAt);
  const label = flight.albumSlotIndex !== null
    ? `Photo ${flight.albumSlotIndex + 1} · ${flight.photoName}`
    : flight.photoName;
  return <div className={`cc-studio-qrow${active ? " active" : ""}`} data-studio="queue-row">
    <button
      type="button"
      className="cc-studio-qmain"
      onClick={onJump}
      title={`View ${label}`}
    >
      <StudioMiniThumb picture={flight.thumbPic} />
      <span className="cc-studio-qcopy">
        <b>{label}</b>
        <small>{`Generating ${flight.nextBadge} · ${flight.modelLabel}`}</small>
      </span>
      <time className="cc-iedit-timer">{elapsed}</time>
    </button>
    <button
      type="button"
      className="cc-beside-act warn cc-studio-qcancel"
      aria-label={`Cancel edit on ${flight.photoName}`}
      title="Cancel this edit"
      onClick={flight.cancel}
    ><Icon name="x" size={11} /></button>
  </div>;
}

function StudioBackgroundQueue({
  flights,
  activeTargetKey,
  onSelectSlot,
}: {
  flights: readonly ActiveStudioFlight[];
  activeTargetKey: string;
  onSelectSlot(slotIndex: number): void;
}) {
  if (flights.length === 0) return null;
  const hasOther = flights.some(item => item.targetKey !== activeTargetKey);
  if (!hasOther && flights.length < 2) return null;

  return <div className="cc-studio-queue" data-studio="background-queue" role="region" aria-label="Running photo edits">
    <div className="cc-studio-qhead">
      <span>{`Running (${flights.length})`}</span>
    </div>
    <div className="cc-studio-qlist">
      {flights.map(item => <StudioFlightQueueRow
        key={item.requestId}
        flight={item}
        active={item.targetKey === activeTargetKey}
        onJump={() => {
          if (item.albumSlotIndex !== null) onSelectSlot(item.albumSlotIndex);
        }}
      />)}
    </div>
  </div>;
}

// ---------- Main Conversation Image Studio ----------

export function ImageStudioHost() {
  const session = useStore(imageStudio, state => state.session);
  const minimized = useStore(imageStudio, state => state.minimized);
  if (!session) return null;
  return <ImageStudioView key={session.key} studio={session} minimized={minimized} />;
}

type StudioDropHover =
  | { kind: "pair" }
  | { kind: "single"; side: "replace" | "beside" };

function draggedItemCount(dt: DataTransfer): number {
  if (!dt.items) return dt.files?.length ?? 0;
  let count = 0;
  for (const item of dt.items) {
    if (item.kind === "file") count++;
  }
  return count;
}

function ImageStudioView({
  studio,
  minimized,
}: {
  studio: ImageStudioSession;
  minimized: boolean;
}) {
  const [localAt, setLocalAt] = useState(studio.at);
  const allGroups = useIterationGroups();
  const live = useLiveIterations(studio.pictures, localAt, studio.rootKey, setLocalAt);
  const { pictures, at } = live;
  const picture = pictures[at] ?? studio.pictures[0];
  const many = pictures.length > 1;
  const hasAlbum = Boolean(studio.album && studio.album.items.length >= 2);
  const hasIterations = live.group !== null && (
    live.group.iterations.length > 1
    || live.group.iterations[0]?.model !== null
  );

  const targetKey = studio.album
    ? `album:${studio.key}:${studio.album.index}`
    : (live.group?.rootKey ?? studio.rootKey ?? (picture.file ? `file:${picture.file.id}` : `single:${studio.key}:${at}`));
  const targetKeyRef = useRef(targetKey);
  targetKeyRef.current = targetKey;

  const { models: editModels } = useImageEditModels();
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [showUsedRegions, setShowUsedRegions] = useState(true);
  const [comparing, setComparing] = useState(false);
  const [sbsCompare, setSbsCompare] = useState(false);
  const [multiCompareOpen, setMultiCompareOpen] = useState(false);
  const [multiBatch, setMultiBatch] = useState<readonly MultiBatchEntry[] | null>(null);
  const [syncZoom, setSyncZoom] = useState(true);
  const [dropHover, setDropHover] = useState<StudioDropHover | null>(null);
  const [secondaryZoomPct, setSecondaryZoomPct] = useState(100);
  const [highlights, setHighlights] = useState<HighlightHistory>(EMPTY_HIGHLIGHTS);
  const [wholeNote, setWholeNote] = useState<string>(() => (
    studio.attachedAt !== null ? (chatAsk.current?.value ?? "") : ""
  ));
  const [userScope, setUserScope] = useState<EditScope | null>(null);
  const [focusedRegionId, setFocusedRegionId] = useState<string | null>(null);
  const [reusedDraft, setReusedDraft] = useState<ReusedEditDraft | null>(null);
  const [retryTarget, setRetryTarget] = useState<ImageIteration | null>(null);
  const [retryOpenSeq, setRetryOpenSeq] = useState(0);
  const [modelConstraint, setModelConstraint] = useState<ModelCanvasConstraint | null>(null);
  const [justCompleted, setJustCompleted] = useState(false);
  const [addingToChat, setAddingToChat] = useState(false);
  const [addedToChatFlash, setAddedToChatFlash] = useState(false);
  const [paneView, setPaneView] = useState<View>(() => current().view);
  const primaryPaneRef = useRef<HTMLDivElement>(null);
  const secondaryPaneRef = useRef<HTMLDivElement>(null);
  const pickerInputRef = useRef<HTMLInputElement>(null);
  const draftsByTargetRef = useRef<Map<string, StudioPhotoDraft>>(new Map());
  const currentDraftRef = useRef<StudioPhotoDraft>({ highlights, wholeNote, userScope });
  currentDraftRef.current = { highlights, wholeNote, userScope };

  const allFlightsMap = useStore(studioFlights, state => state.flights);
  const runningFlights = useMemo(
    () => Object.values(allFlightsMap).sort((a, b) => a.startedAt - b.startedAt),
    [allFlightsMap],
  );
  const activeStudioFlight: ActiveStudioFlight | null = allFlightsMap[targetKey] ?? null;
  const flight: EditFlightState | null = activeStudioFlight;
  const anyFlightRunning = runningFlights.length > 0;
  const primaryRunningFlight: ActiveStudioFlight | null = activeStudioFlight ?? runningFlights[0] ?? null;

  const pendingReuseRef = useRef<{
    targetKey: string;
    history: HighlightHistory;
    focusId: string | null;
  } | null>(null);
  const prevKeyRef = useRef<string | null>(live.activeIteration?.key ?? null);
  const flightRef = useRef<EditFlightState | null>(null);
  flightRef.current = flight;
  const anyFlightRef = useRef(anyFlightRunning);
  anyFlightRef.current = anyFlightRunning;

  const companionPic = studio.companion?.picture ?? null;
  const siblingCandidates = useMemo(
    () => siblingIterationsFor(live.group, live.activeIteration),
    [live.group, live.activeIteration],
  );
  const multiItems = useMemo(
    () => resolveMultiCompareItems({
      batch: multiBatch,
      group: live.group,
      activeIteration: live.activeIteration,
      models: editModels,
    }),
    [multiBatch, live.group, live.activeIteration, editModels],
  );
  const showingMultiCompare = multiCompareOpen && flight === null && multiItems.length >= 2;
  const secondPic = !showingMultiCompare
    ? (companionPic ?? (sbsCompare && live.compareIteration ? live.compareIteration.viewerPic : null))
    : null;
  const sideBySide = secondPic !== null;
  const compareTarget = !sideBySide && !showingMultiCompare ? live.compareIteration : null;
  const peeking = useHoldToPeek(!minimized && flight === null && compareTarget !== null);
  const wipeActive = compareTarget !== null && comparing;
  const peekOnly = compareTarget !== null && !comparing && peeking;
  const hasUsedRegions = Boolean(
    live.activeIteration
    && (live.activeIteration.editBoxes.length > 0 || live.activeIteration.editPolygons.length > 0),
  );
  const canAdjustUsedRegions = Boolean(
    live.activeIteration && reconstructIterationDraft(live.activeIteration) !== null,
  );

  const selectAlbumSlot = (nextSlotIndex: number) => {
    if (!studio.album) return;
    const clamped = Math.min(Math.max(0, nextSlotIndex), studio.album.items.length - 1);
    if (clamped === studio.album.index) return;
    draftsByTargetRef.current.set(targetKeyRef.current, currentDraftRef.current);
    const target = resolveAlbumSlotTarget(allGroups, studio.album.items, clamped, true);
    selectImageStudioAlbumSlot({
      index: clamped,
      pictures: target.pictures,
      at: target.at,
      rootKey: target.rootKey,
    });
  };

  const prevAlbumSlotRef = useRef<number | null>(studio.album?.index ?? null);
  useLayoutEffect(() => {
    const currentSlot = studio.album?.index ?? null;
    if (prevAlbumSlotRef.current !== currentSlot) {
      prevAlbumSlotRef.current = currentSlot;
      const incomingKey = studio.album ? `album:${studio.key}:${studio.album.index}` : targetKey;
      const savedDraft = draftsByTargetRef.current.get(incomingKey) ?? null;
      setLocalAt(studio.at);
      setComparing(false);
      setMultiCompareOpen(false);
      setMultiBatch(null);
      setRetryTarget(null);
      pendingReuseRef.current = null;
      setHighlights(savedDraft ? savedDraft.highlights : EMPTY_HIGHLIGHTS);
      setWholeNote(savedDraft ? savedDraft.wholeNote : "");
      setUserScope(savedDraft ? savedDraft.userScope : null);
      setFocusedRegionId(null);
      setAddedToChatFlash(false);
    }
  }, [studio.album?.index, studio.at, studio.key, targetKey]);

  const prevVersionTargetRef = useRef<{ slot: number | null; iterKey: string | null }>({
    slot: studio.album?.index ?? null,
    iterKey: live.activeIteration?.key ?? null,
  });
  useEffect(() => {
    const slotNow = studio.album?.index ?? null;
    const iterNow = live.activeIteration?.key ?? null;
    const prev = prevVersionTargetRef.current;
    prevVersionTargetRef.current = { slot: slotNow, iterKey: iterNow };
    if (prev.slot !== slotNow) return;
    setComparing(false);
    const pending = pendingReuseRef.current;
    if (pending && iterNow === pending.targetKey) {
      pendingReuseRef.current = null;
      setHighlights(pending.history);
      setFocusedRegionId(pending.focusId);
      return;
    }
    if (prev.iterKey !== iterNow) {
      pendingReuseRef.current = null;
      setHighlights(EMPTY_HIGHLIGHTS);
      setFocusedRegionId(null);
      setAddedToChatFlash(false);
    }
  }, [at, live.activeIteration?.key, studio.album?.index]);

  useEffect(() => {
    if (minimized) return;
    return pushLayer(() => {
      if (anyFlightRef.current) minimizeImageStudio();
      else closeImageStudio();
    });
  }, [minimized]);

  useEffect(() => {
    if (minimized) return;
    const stepVersion = (dir: -1 | 1): boolean => {
      if (flightRef.current || pictures.length <= 1) return false;
      if (live.group) {
        const { visible } = visibleGroupIterations(live.group, iterationPrefs.getState().hidden);
        if (dir < 0) {
          const prev = [...visible].reverse().find(entry => entry.index < at);
          if (prev) {
            live.selectIndex(prev.index);
            return true;
          }
        } else {
          const next = visible.find(entry => entry.index > at);
          if (next) {
            live.selectIndex(next.index);
            return true;
          }
        }
        return false;
      }
      const nextIdx = at + dir;
      if (nextIdx >= 0 && nextIdx < pictures.length) {
        live.selectIndex(nextIdx);
        return true;
      }
      return false;
    };

    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target;
      if (
        target instanceof HTMLInputElement
        || target instanceof HTMLTextAreaElement
        || (target instanceof HTMLElement && (target.isContentEditable || target.getAttribute("role") === "slider"))
      ) {
        return;
      }
      if (event.key === "]" || event.key === "[") {
        event.preventDefault();
        setSidebarOpen(on => !on);
        return;
      }
      if ((event.key === "h" || event.key === "H") && hasUsedRegions && !flightRef.current) {
        event.preventDefault();
        setShowUsedRegions(on => !on);
        return;
      }
      if (studio.album && studio.album.items.length >= 2) {
        if (event.key === "ArrowLeft") {
          if (studio.album.index > 0) {
            event.preventDefault();
            selectAlbumSlot(studio.album.index - 1);
          }
          return;
        }
        if (event.key === "ArrowRight") {
          if (studio.album.index < studio.album.items.length - 1) {
            event.preventDefault();
            selectAlbumSlot(studio.album.index + 1);
          }
          return;
        }
        if (event.key === "ArrowUp") {
          if (stepVersion(-1)) event.preventDefault();
          return;
        }
        if (event.key === "ArrowDown") {
          if (stepVersion(1)) event.preventDefault();
          return;
        }
        return;
      }
      if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
        if (stepVersion(-1)) event.preventDefault();
      } else if (event.key === "ArrowRight" || event.key === "ArrowDown") {
        if (stepVersion(1)) event.preventDefault();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [minimized, pictures.length, at, live, hasUsedRegions, studio.album, allGroups]);

  useEffect(() => {
    const host = secondaryPaneRef.current;
    if (!host || !sideBySide) {
      setSecondaryZoomPct(100);
      return;
    }
    const readSecondaryZoom = () => {
      const pct = Number(host.dataset.zoomPct || "100");
      setSecondaryZoomPct(Number.isFinite(pct) && pct > 0 ? pct : 100);
    };
    readSecondaryZoom();
    host.addEventListener("thingy:zoom", readSecondaryZoom);
    return () => host.removeEventListener("thingy:zoom", readSecondaryZoom);
  }, [sideBySide, secondPic]);

  useEffect(() => {
    if (!sideBySide || !syncZoom) return;
    const primary = primaryPaneRef.current;
    const secondary = secondaryPaneRef.current;
    if (!primary || !secondary) return;
    const broadcast = () => primary.dispatchEvent(new Event("thingy:zoom-broadcast"));
    broadcast();
    secondary.addEventListener("load", broadcast, true);
    return () => secondary.removeEventListener("load", broadcast, true);
  }, [sideBySide, syncZoom, secondPic]);

  useEffect(() => {
    const nextKey = live.activeIteration?.key ?? null;
    if (prevKeyRef.current !== null && nextKey !== null && nextKey !== prevKeyRef.current) {
      setJustCompleted(true);
      const timer = setTimeout(() => setJustCompleted(false), 950);
      prevKeyRef.current = nextKey;
      return () => clearTimeout(timer);
    }
    prevKeyRef.current = nextKey;
  }, [live.activeIteration?.key]);

  useEffect(() => {
    if (!addedToChatFlash) return;
    const timer = setTimeout(() => setAddedToChatFlash(false), 1600);
    return () => clearTimeout(timer);
  }, [addedToChatFlash]);

  useEffect(() => {
    const onPaneChange = (now: { view: View; session: string | null }) => {
      setPaneView(now.view);
      if (now.view !== "chat") {
        minimizeImageStudio();
        return;
      }
      const boundSession = imageStudio.getState().session?.chatSession ?? null;
      if (now.session !== boundSession) {
        if (anyFlightRef.current) minimizeImageStudio();
        else closeImageStudio();
      }
    };
    changeListeners.push(onPaneChange);
    return () => {
      const idx = changeListeners.indexOf(onPaneChange);
      if (idx >= 0) changeListeners.splice(idx, 1);
    };
  }, []);

  const name = pictureName(picture);
  const albumPart = studio.album && studio.album.items.length >= 2
    ? `Photo ${studio.album.index + 1} of ${studio.album.items.length}`
    : "";
  const versionPart = live.activeIteration && (live.group?.iterations.length ?? 0) > 1
    ? `${live.activeIteration.badge} (${at + 1} of ${pictures.length})`
    : (live.activeIteration?.badge && live.activeIteration.model ? live.activeIteration.badge : (!hasAlbum && many ? `${at + 1} of ${pictures.length}` : ""));
  const about = [
    albumPart,
    versionPart,
    sideBySide && companionPic ? `Side by side with ${pictureName(companionPic)}` : "",
    picture.file ? [fileKind(picture.file), picture.file.size ? fileSize(picture.file.size) : ""].filter(Boolean).join(", ") : "",
  ].filter(Boolean).join(" · ");
  const keeps = Boolean(picture.file || picture.saves);
  const save = () => { if (picture.file) void savePic(picture.file); else void saveUrl(picture.url, picture.name || "image"); };
  const copy = () => { if (picture.file) void copyPic(picture.file); else void copyUrl(picture.url); };
  const onAddPhotoToChat = async (targetPic: ViewerPic = picture) => {
    if (addingToChat) return;
    setAddingToChat(true);
    try {
      const ok = await addViewerPicToChat(targetPic);
      if (ok && targetPic === picture) {
        setAddedToChatFlash(true);
      }
    } finally {
      setAddingToChat(false);
    }
  };
  const upcomingBadge = nextVersionBadge(live.group);
  const elapsed = useFlightElapsed(primaryRunningFlight?.startedAt ?? null);

  const reuseIterationMarks = (target: ImageIteration) => {
    if (flightRef.current !== null) return;
    const draft = reconstructIterationDraft(target);
    if (!draft) return;

    const focusId = draft.history.regions[0]?.id ?? null;
    const parentIndex = target.parentKey !== null && live.group
      ? live.group.iterations.findIndex(item => item.key === target.parentKey)
      : -1;
    const parent = parentIndex >= 0 && live.group ? live.group.iterations[parentIndex] : null;

    setComparing(false);
    if (parent) {
      unhideGroupVersions([parent.key]);
    }
    if (parent && parentIndex !== at) {
      pendingReuseRef.current = {
        targetKey: parent.key,
        history: draft.history,
        focusId,
      };
      setHighlights(draft.history);
      setFocusedRegionId(focusId);
      live.selectIndex(parentIndex);
    } else {
      pendingReuseRef.current = null;
      setHighlights(draft.history);
      setFocusedRegionId(focusId);
    }
    setReusedDraft(prev => ({
      seq: (prev?.seq ?? 0) + 1,
      wholeNote: draft.wholeNote,
      scope: draft.scope,
      hasMarks: hasAnyAnnotations(draft.history),
    }));
  };

  const beginRetryFor = (target: ImageIteration) => {
    if (flightRef.current !== null || !canRetryIteration(live.group, target)) return;
    setRetryTarget(target);
    setRetryOpenSeq(seq => seq + 1);
  };

  useEffect(() => {
    if (!studio.pendingRetryKey || !live.group) return;
    const match = live.group.iterations.find(item => item.key === studio.pendingRetryKey) ?? null;
    clearImageStudioPendingRetry();
    if (match && canRetryIteration(live.group, match)) {
      setRetryTarget(match);
      setRetryOpenSeq(seq => seq + 1);
    }
  }, [studio.pendingRetryKey, live.group]);

  const openPicContextMenu = (event: ReactMouseEvent, targetPic: ViewerPic, inChain: boolean) => {
    if (MOBILE) return;
    const items: MenuItem[] = [
      {
        label: "Add photo to chat",
        on: () => { void onAddPhotoToChat(targetPic); },
      },
    ];
    if (inChain && flight === null && live.activeIteration) {
      if (reconstructIterationDraft(live.activeIteration) !== null) {
        const target = live.activeIteration;
        items.push({
          label: "Reuse marks and prompt",
          on: () => reuseIterationMarks(target),
        });
      }
      if (canRetryIteration(live.group, live.activeIteration)) {
        const target = live.activeIteration;
        items.push({
          label: "Retry with another model…",
          on: () => beginRetryFor(target),
        });
      }
    }
    if (studio.attachedUrl === null || targetPic.file) {
      items.push({
        label: "Open in side panel",
        on: () => {
          if (inChain) openPictureInSidePanel(pictures, at, false);
          else openPictureInSidePanel([targetPic], 0, false);
        },
      });
    }
    if (targetPic.file || targetPic.saves) {
      items.push({
        label: "Copy picture",
        on: () => { if (targetPic.file) void copyPic(targetPic.file); else void copyUrl(targetPic.url); },
      });
      items.push({
        label: "Save to Downloads",
        on: () => { if (targetPic.file) void savePic(targetPic.file); else void saveUrl(targetPic.url, targetPic.name || "image"); },
      });
    }
    if (items.length > 0) {
      openMenu(event.nativeEvent, pictureName(targetPic), items);
    }
  };

  const applyStudioFiles = async (files: Iterable<File>, mode: "auto" | "replace" | "beside") => {
    const { images, error } = await readStudioImageFiles(files, 2);
    if (error && images.length === 0) {
      attachError(error);
      return;
    }
    if (images.length >= 2) {
      setComparing(false);
      setSbsCompare(false);
      setHighlights(EMPTY_HIGHLIGHTS);
      replaceImageStudioPictures(
        [{ url: images[0].url, saves: true, name: images[0].name }],
        0,
        { picture: { url: images[1].url, saves: true, name: images[1].name }, attachedUrl: null },
      );
      return;
    }
    if (images.length === 1) {
      const picked: ViewerPic = { url: images[0].url, saves: true, name: images[0].name };
      if (mode === "replace") {
        setComparing(false);
        setHighlights(EMPTY_HIGHLIGHTS);
        replaceImageStudioPictures([picked], 0);
      } else {
        setComparing(false);
        setSbsCompare(false);
        setImageStudioCompanion({ picture: picked, attachedUrl: null });
      }
    }
  };

  const onStudioDragOver = (event: DragEvent<HTMLElement>) => {
    const dt = event.dataTransfer;
    if (!dt?.types.includes("Files") || flight !== null) return;
    event.preventDefault();
    event.stopPropagation();
    dt.dropEffect = "copy";
    const count = draggedItemCount(dt);
    if (count >= 2) {
      if (dropHover?.kind !== "pair") setDropHover({ kind: "pair" });
      return;
    }
    const box = event.currentTarget.getBoundingClientRect();
    const side: "replace" | "beside" = event.clientX < box.left + box.width * 0.42 ? "replace" : "beside";
    if (dropHover?.kind !== "single" || dropHover.side !== side) {
      setDropHover({ kind: "single", side });
    }
  };

  const onStudioDragLeave = (event: DragEvent<HTMLElement>) => {
    event.stopPropagation();
    const into = event.relatedTarget instanceof Node ? event.relatedTarget : null;
    if (!into || !event.currentTarget.contains(into)) {
      setDropHover(null);
    }
  };

  const onStudioDrop = (event: DragEvent<HTMLElement>) => {
    const dt = event.dataTransfer;
    const hover = dropHover;
    setDropHover(null);
    if (!dt?.files.length || flight !== null) return;
    event.preventDefault();
    event.stopPropagation();
    const mode = hover?.kind === "single" ? hover.side : "auto";
    void applyStudioFiles(dt.files, mode);
  };

  const onToggleSideBySide = () => {
    if (showingMultiCompare) {
      setMultiCompareOpen(false);
      setMultiBatch(null);
    }
    if (companionPic) {
      setImageStudioCompanion(null);
      setShowUsedRegions(true);
      return;
    }
    if (live.compareIteration) {
      setComparing(false);
      setSbsCompare(on => {
        const next = !on;
        setShowUsedRegions(!next);
        return next;
      });
      return;
    }
    pickerInputRef.current?.click();
  };

  const syntheticGroup: IterationGroup | null = live.group ?? (flight ? {
    rootKey: "draft",
    iterations: [{
      key: "draft:0",
      step: 0,
      badge: "Original",
      name,
      prompt: "",
      costUsd: null,
      inputTokens: null,
      outputTokens: null,
      totalTokens: null,
      model: null,
      lockedPixels: false,
      cropEdit: false,
      size: null,
      editBoxes: [],
      editPolygons: [],
      expandPadding: null,
      parentKey: null,
      fileId: picture.file?.id ?? null,
      viewerPic: picture,
    }],
  } : null);
  const showStrip = (hasIterations || flight !== null) && syntheticGroup !== null;
  const primaryLabel = live.activeIteration?.badge ?? name;
  const secondaryLabel = companionPic
    ? `Image 2 · ${pictureName(companionPic)}`
    : (live.compareIteration ? `Compare · ${live.compareIteration.badge}` : "Second image");

  return <>
    {minimized && (paneView === "chat" || anyFlightRunning) && <div
      id="image-studio-mini"
      className={`cc-studio-mini${anyFlightRunning ? " running" : ""}`}
      role="region"
      aria-label="Minimized image editor"
    >
      <button
        type="button"
        className="cc-studio-mini-main"
        onClick={expandImageStudio}
        title={anyFlightRunning ? "Expand Image Studio" : "Resume in Image Studio"}
      >
        <StudioMiniThumb picture={primaryRunningFlight ? primaryRunningFlight.thumbPic : picture} />
        {anyFlightRunning && <span className="cc-iedit-orbit sm" aria-hidden="true" />}
        <span className="cc-studio-mini-copy">
          <b>{runningFlights.length >= 2
            ? `${runningFlights.length} photos editing…`
            : (primaryRunningFlight
              ? `Generating ${primaryRunningFlight.nextBadge}…`
              : (justCompleted && live.activeIteration
                ? `${live.activeIteration.badge} ready · ${name}`
                : `Editing ${name}`))}</b>
          <small>{primaryRunningFlight
            ? `${primaryRunningFlight.modelLabel} · ${elapsed}`
            : (hasAnyAnnotations(highlights)
              ? "Marked changes paused in Image Studio"
              : (live.activeIteration ? `${live.activeIteration.badge} paused in Image Studio` : "Paused in Image Studio"))}</small>
        </span>
      </button>
      <div className="cc-studio-mini-acts">
        <button
          type="button"
          className="cc-beside-act"
          data-studio="expand"
          aria-label={anyFlightRunning ? "Expand image editor" : "Resume image editor"}
          title={anyFlightRunning ? "Expand" : "Resume"}
          onClick={expandImageStudio}
        ><ExpandStudioIcon /></button>
        {runningFlights.length === 1 && primaryRunningFlight ? <button
          type="button"
          className="cc-beside-act warn"
          data-studio="cancel-mini"
          aria-label="Cancel edit"
          title="Cancel edit"
          onClick={primaryRunningFlight.cancel}
        ><StopSquareIcon /></button> : (!anyFlightRunning && <button
          type="button"
          className="cc-beside-act"
          data-studio="close-mini"
          aria-label="Close minimized image editor"
          title="Close"
          onClick={closeImageStudio}
        ><Icon name="x" size={12} /></button>)}
      </div>
    </div>}

    <section
      id="image-studio"
      className="cc-studio"
      aria-label={`Image editor: ${name}`}
      hidden={minimized}
      onDragOver={onStudioDragOver}
      onDragLeave={onStudioDragLeave}
      onDrop={onStudioDrop}
    >
      <input
        ref={pickerInputRef}
        type="file"
        accept="image/*"
        multiple
        hidden
        aria-hidden="true"
        tabIndex={-1}
        onChange={event => {
          const files = event.currentTarget.files ? [...event.currentTarget.files] : [];
          event.currentTarget.value = "";
          if (files.length > 0) void applyStudioFiles(files, "beside");
        }}
      />

      <header className="cc-studio-head">
        <button
          type="button"
          className="cc-beside-act cc-studio-back"
          data-studio="minimize"
          aria-label="Minimize to conversation"
          title={anyFlightRunning ? "Minimize to conversation (Esc)" : "Minimize to conversation"}
          onClick={minimizeImageStudio}
        ><MinimizeStudioIcon /></button>
        <div className="cc-studio-title">
          <b>{name}</b>
          {about && <small>{about}</small>}
        </div>
        <div className="cc-studio-acts">
          {anyFlightRunning && <span
            className="cc-studio-queue-pill"
            data-studio="queue-pill"
            role="status"
            title={`${runningFlights.length} photo edit${runningFlights.length === 1 ? "" : "s"} running`}
          >
            <span className="cc-iedit-orbit xs" aria-hidden="true" />
            <span>{`${runningFlights.length} editing`}</span>
          </span>}
          <button
            type="button"
            className={`cc-studio-chat-btn${addedToChatFlash ? " added" : ""}`}
            data-studio="add-to-chat"
            aria-label="Add photo to chat"
            disabled={addingToChat}
            title="Attach this photo version to your chat message without sending a prompt"
            onClick={() => void onAddPhotoToChat()}
          >
            {addedToChatFlash ? <Icon name="check" size={13} /> : <AddImageIcon />}
            <span>{addedToChatFlash ? "Added to chat" : "Add to chat"}</span>
          </button>
          {hasUsedRegions && <button
            type="button"
            className="cc-beside-act"
            data-studio="used-regions-toggle"
            aria-label="Show edit area"
            aria-pressed={showUsedRegions}
            disabled={flight !== null}
            title={showUsedRegions ? "Hide edited area outline (H)" : "Show edited area outline (H)"}
            onClick={() => setShowUsedRegions(on => !on)}
          ><UsedRegionFrameIcon /></button>}
          {compareTarget && <button
            type="button"
            className="cc-beside-act"
            data-studio="wipe-toggle"
            aria-label="Before and after wipe"
            aria-pressed={comparing}
            disabled={flight !== null}
            title={comparing
              ? `Exit before/after wipe (${compareTarget.badge})`
              : `Before/after wipe with ${compareTarget.badge} (hold \\ to peek)`}
            onClick={() => setComparing(on => !on)}
          ><CompareSplitIcon /></button>}
          <button
            type="button"
            className="cc-beside-act"
            data-studio="sbs-toggle"
            aria-label="Side by side"
            aria-pressed={sideBySide}
            disabled={flight !== null}
            title="Side by side (or drag and drop 2 images)"
            onClick={onToggleSideBySide}
          ><SideBySideIcon /></button>
          <button
            type="button"
            className="cc-beside-act"
            data-studio="panel-toggle"
            aria-label={sidebarOpen ? "Hide edit panel" : "Show edit panel"}
            aria-pressed={sidebarOpen}
            title={sidebarOpen ? "Hide right edit panel (])" : "Show right edit panel (])"}
            onClick={() => setSidebarOpen(on => !on)}
          ><SidebarPanelIcon /></button>
          {keeps && <>
            <button type="button" className="cc-beside-act" aria-label="Copy picture" title="Copy picture" onClick={copy}><Icon name="copy" size={15} /></button>
            <button type="button" className="cc-beside-act" aria-label="Save to Downloads" title="Save to Downloads" onClick={save}><Icon name="save" size={15} /></button>
          </>}
          {flight && <button
            type="button"
            className="cc-beside-act warn"
            data-studio="cancel"
            aria-label="Cancel edit"
            title="Cancel edit on this photo"
            onClick={flight.cancel}
          ><StopSquareIcon /></button>}
          {!anyFlightRunning && <button
            type="button"
            className="cc-beside-act"
            data-studio="close"
            aria-label="Close image editor"
            title="Close (Esc)"
            onClick={closeImageStudio}
          ><Icon name="x" size={13} /></button>}
        </div>
      </header>

      {studio.album && studio.album.items.length >= 2 && <StudioAlbumBar
        studioKey={studio.key}
        album={studio.album}
        groups={allGroups}
        onSelectSlot={selectAlbumSlot}
      />}

      <div className="cc-studio-workspace">
      <div
        className={`cc-studio-stage${showingMultiCompare ? " multi" : `${sideBySide ? " sbs" : ""}${wipeActive || peekOnly ? " wipe" : ""}`}`}
        data-zoom-sync={wipeActive || peekOnly || syncZoom ? "1" : "0"}
      >
        {showingMultiCompare ? <MultiModelCompareGrid
          items={multiItems}
          activeKey={live.activeIteration?.key ?? (picture.file ? `file:${picture.file.id}` : null)}
          syncZoom={syncZoom}
          onToggleSyncZoom={() => setSyncZoom(on => !on)}
          onUseItem={item => {
            setMultiCompareOpen(false);
            setMultiBatch(null);
            setComparing(false);
            if (item.picture.file) {
              promoteImageStudioToFile(S.session, item.picture.file);
            }
            if (item.fileId) {
              live.selectFileId(item.fileId);
            }
          }}
          onExit={() => {
            setMultiCompareOpen(false);
            setMultiBatch(null);
          }}
          onContextMenu={(event, targetPic) => openPicContextMenu(event, targetPic, false)}
        /> : <div
          ref={primaryPaneRef}
          className="cc-studio-pane primary"
          data-studio-pane="primary"
          onContextMenu={event => openPicContextMenu(event, picture, true)}
        >
          <div className="cc-studio-picture">
            {wipeActive && compareTarget ? <ImageWipeCurtain
              beforePic={compareTarget.viewerPic}
              afterPic={picture}
              beforeKey={`before:${compareTarget.key}`}
              afterKey={`after:${at}:${live.activeIteration?.key ?? picture.file?.id ?? picture.url}`}
              beforeBadge={compareTarget.badge}
              afterBadge={primaryLabel}
              peeking={peeking}
            /> : <>
              <ViewerImage
                key={`${at}:${live.activeIteration?.key ?? picture.file?.id ?? picture.url}`}
                picture={picture}
              />
              {peekOnly && compareTarget && <ImagePeekLayer
                beforePic={compareTarget.viewerPic}
                beforeKey={`peek:${compareTarget.key}`}
                beforeBadge={compareTarget.badge}
              />}
            </>}
          </div>
          {sideBySide && <span className="cc-studio-pane-tag" aria-hidden="true">{`Editing · ${primaryLabel}`}</span>}
          {!wipeActive && !peekOnly && (
            (modelConstraint?.scope === "expand" || flight?.scope === "expand")
              ? <ImageExpandOverlay
                  container={primaryPaneRef}
                  baseSize={modelConstraint ? { width: modelConstraint.baseWidth, height: modelConstraint.baseHeight } : null}
                  padding={modelConstraint?.expandPadding ?? { top: 125, right: 125, bottom: 125, left: 125 }}
                  onChangePadding={next => modelConstraint?.onExpandPaddingChange?.(next)}
                  flight={flight}
                />
              : <ImageHighlightOverlay
                  container={primaryPaneRef}
                  history={highlights}
                  setHistory={setHighlights}
                  onFocusRegion={setFocusedRegionId}
                  modelConstraint={modelConstraint}
                  flight={flight}
                  justCompleted={justCompleted}
                  showIdleHint={!hasIterations && !hasUsedRegions && !sideBySide}
                  handleEscape={false}
                  onClose={closeImageStudio}
                />
          )}
          {hasUsedRegions
            && showUsedRegions
            && flight === null
            && !wipeActive
            && !peekOnly
            && !showingMultiCompare
            && modelConstraint?.scope !== "expand"
            && !hasAnyAnnotations(highlights)
            && live.activeIteration && <ImageUsedRegionsOverlay
              container={primaryPaneRef}
              iteration={live.activeIteration}
              canAdjust={canAdjustUsedRegions}
              onAdjust={reuseIterationMarks}
              onHide={() => setShowUsedRegions(false)}
            />}
          {studio.album && studio.album.items.length >= 2 ? <>
            {studio.album.index > 0 && <button
              type="button"
              className="cc-studio-nav prev"
              aria-label="Previous album photo"
              title="Previous photo (←)"
              onClick={() => selectAlbumSlot(studio.album!.index - 1)}
            ><BackArrowIcon /></button>}
            {studio.album.index < studio.album.items.length - 1 && <button
              type="button"
              className="cc-studio-nav next"
              aria-label="Next album photo"
              title="Next photo (→)"
              onClick={() => selectAlbumSlot(studio.album!.index + 1)}
            ><NextArrowIcon /></button>}
          </> : (!hasIterations && many && !flight && <>
            {at > 0 && <button
              type="button"
              className="cc-studio-nav prev"
              aria-label="Previous picture"
              onClick={() => live.selectIndex(at - 1)}
            ><BackArrowIcon /></button>}
            {at < pictures.length - 1 && <button
              type="button"
              className="cc-studio-nav next"
              aria-label="Next picture"
              onClick={() => live.selectIndex(at + 1)}
            ><NextArrowIcon /></button>}
          </>)}
        </div>}

        {sideBySide && secondPic && <div
          ref={secondaryPaneRef}
          className="cc-studio-pane secondary"
          data-studio-pane="secondary"
          aria-label="Side-by-side reference image"
          onContextMenu={event => openPicContextMenu(event, secondPic, false)}
        >
          <div className="cc-studio-pane-bar">
            <span className="cc-studio-pane-name" title={secondaryLabel}>{secondaryLabel}</span>
            <div className="cc-studio-pane-acts">
              <button
                type="button"
                className="cc-studio-icon-btn"
                data-studio="sync-zoom"
                aria-label="Sync zoom and focus"
                aria-pressed={syncZoom}
                title={syncZoom ? "Zoom and focus synced across both images" : "Sync zoom and focus across both images"}
                onClick={() => setSyncZoom(on => !on)}
              ><LinkZoomIcon linked={syncZoom} /></button>
              {companionPic && <button
                type="button"
                className="cc-studio-icon-btn"
                data-studio="swap-sbs"
                disabled={flight !== null}
                aria-label="Swap left and right images"
                title="Swap left and right images"
                onClick={() => {
                  setHighlights(EMPTY_HIGHLIGHTS);
                  swapImageStudioCompanion(picture, studio.attachedUrl);
                }}
              ><SwapPanesIcon /></button>}
              <button
                type="button"
                className="cc-studio-icon-btn"
                data-studio="pick-sbs"
                disabled={flight !== null}
                aria-label="Choose second image"
                title="Choose second image"
                onClick={() => pickerInputRef.current?.click()}
              ><AddImageIcon /></button>
              <button
                type="button"
                className="cc-studio-icon-btn"
                data-studio="close-sbs"
                aria-label="Close side-by-side image"
                title="Close side-by-side view"
                onClick={() => {
                  if (companionPic) setImageStudioCompanion(null);
                  else setSbsCompare(false);
                  setShowUsedRegions(true);
                }}
              ><Icon name="x" size={11} /></button>
            </div>
          </div>
          <div className="cc-studio-picture">
            <ViewerImage
              key={`sbs:${secondPic.file?.id ?? secondPic.url}`}
              picture={secondPic}
            />
          </div>
          {secondaryZoomPct > 100 && <button
            type="button"
            className="cc-iedit-zoom"
            aria-label={`Reset reference zoom from ${secondaryZoomPct}%`}
            title="Reset zoom to 100%"
            onClick={() => secondaryPaneRef.current?.dispatchEvent(new CustomEvent("thingy:zoom-reset"))}
          ><span>{`${secondaryZoomPct}%`}</span><ResetZoomIcon /></button>}
        </div>}

        {dropHover && <div className="cc-studio-drop" data-studio-drop={dropHover.kind}>
          {dropHover.kind === "pair" ? <div className="cc-studio-drop-zone active">
            <SideBySideIcon />
            <strong>View 2 images side by side</strong>
            <span>Left image opens for editing · right image sits beside it for comparison or reference</span>
          </div> : <>
            <div
              className={`cc-studio-drop-zone${dropHover.side === "replace" ? " active" : ""}`}
              data-studio-drop-side="replace"
            >
              <Icon name="image" size={20} />
              <strong>Replace main image</strong>
              <span>Edit the dropped image on the main stage</span>
            </div>
            <div
              className={`cc-studio-drop-zone${dropHover.side === "beside" ? " active" : ""}`}
              data-studio-drop-side="beside"
            >
              <SideBySideIcon />
              <strong>Open side by side</strong>
              <span>Place beside the current image to compare or reference</span>
            </div>
          </>}
        </div>}
      </div>

      <aside
        className="cc-studio-sidebar"
        data-studio="sidebar"
        aria-label="Image edit inspector"
        hidden={!sidebarOpen}
      >
        <ImageEditBar
          layout="sidebar"
          allowMultiCompare
          attachedAt={studio.attachedAt}
          attachedUrl={studio.attachedUrl}
          companion={studio.companion}
          companionContainer={secondaryPaneRef}
          container={primaryPaneRef}
          group={live.group}
          picture={picture}
          iteration={live.activeIteration}
          nextBadge={upcomingBadge}
          stageKey={showingMultiCompare ? "multi" : "single"}
          flightTargetKey={targetKey}
          studioKey={studio.key}
          albumSlotIndex={studio.album?.index ?? null}
          photoName={name}
          controlledWholeNote={wholeNote}
          onWholeNoteChange={setWholeNote}
          controlledUserScope={userScope}
          onUserScopeChange={setUserScope}
          onFlightLaunched={launchedKey => {
            draftsByTargetRef.current.delete(launchedKey);
            if (targetKeyRef.current === launchedKey) {
              setComparing(false);
              setMultiCompareOpen(false);
              setMultiBatch(null);
              setHighlights(EMPTY_HIGHLIGHTS);
              setWholeNote("");
            }
          }}
          onFlightFailedOrCancelled={(failedKey, savedDraft) => {
            draftsByTargetRef.current.set(failedKey, savedDraft);
            if (targetKeyRef.current === failedKey) {
              setHighlights(savedDraft.highlights);
              setWholeNote(savedDraft.wholeNote);
              setUserScope(savedDraft.userScope);
            }
          }}
          onTargetSaved={({ targetKey: savedKey, albumSlotIndex: savedSlot, sessionId, file, extraFiles, models: batchModels }) => {
            draftsByTargetRef.current.delete(savedKey);
            const stillViewingSavedTarget = promoteImageStudioTargetFile({
              studioKey: studio.key,
              albumSlotIndex: savedSlot,
              chatSession: sessionId,
              file,
            }) && targetKeyRef.current === savedKey;

            if (stillViewingSavedTarget) {
              setComparing(false);
              live.selectFileId(file.id);
              if (extraFiles.length > 0) {
                const allFiles = [file, ...extraFiles];
                setSbsCompare(false);
                setSyncZoom(true);
                setMultiBatch(allFiles.map((saved, idx) => ({
                  file: saved,
                  modelId: batchModels[idx] ?? null,
                })));
                setMultiCompareOpen(true);
              } else {
                setMultiBatch(null);
                setMultiCompareOpen(false);
              }
            }
          }}
          history={highlights}
          setHistory={setHighlights}
          focusedRegionId={focusedRegionId}
          reusedDraft={reusedDraft}
          retryTarget={retryTarget}
          retryOpenSeq={retryOpenSeq}
          onClearRetryTarget={() => setRetryTarget(null)}
          onModelConstraintChange={setModelConstraint}
          onSent={({ sessionId, file, extraFiles, models: batchModels }) => {
            setComparing(false);
            promoteImageStudioToFile(sessionId, file);
            live.selectFileId(file.id);
            if (extraFiles.length > 0) {
              const allFiles = [file, ...extraFiles];
              setSbsCompare(false);
              setSyncZoom(true);
              setMultiBatch(allFiles.map((saved, idx) => ({
                file: saved,
                modelId: batchModels[idx] ?? null,
              })));
              setMultiCompareOpen(true);
            } else {
              setMultiBatch(null);
              setMultiCompareOpen(false);
            }
          }}
        />

        <StudioBackgroundQueue
          flights={runningFlights}
          activeTargetKey={targetKey}
          onSelectSlot={selectAlbumSlot}
        />

        {showStrip && syntheticGroup && <IterationsStrip
          layout="sidebar"
          group={syntheticGroup}
          at={live.group ? at : 0}
          comparing={comparing}
          setComparing={on => {
            if (on) {
              if (sbsCompare) {
                setSbsCompare(false);
                setShowUsedRegions(true);
              }
              setMultiCompareOpen(false);
              setMultiBatch(null);
            }
            setComparing(on);
          }}
          compareTarget={live.compareIteration}
          sideBySide={sideBySide}
          onToggleSideBySide={onToggleSideBySide}
          multiCompareCount={multiBatch && multiBatch.length >= 2 ? multiBatch.length : siblingCandidates.length}
          multiComparing={showingMultiCompare}
          onToggleMultiCompare={() => {
            setComparing(false);
            setSbsCompare(false);
            if (showingMultiCompare) {
              setMultiCompareOpen(false);
              setMultiBatch(null);
            } else {
              setSyncZoom(true);
              setMultiCompareOpen(true);
            }
          }}
          flight={flight}
          onSelect={index => {
            setComparing(false);
            const target = syntheticGroup.iterations[index];
            if (showingMultiCompare && target && !multiItems.some(item => item.key === target.key)) {
              setMultiCompareOpen(false);
              setMultiBatch(null);
            }
            live.selectIndex(index);
          }}
          onRequestRetry={beginRetryFor}
          onReuseIteration={reuseIterationMarks}
        />}
      </aside>
      </div>
    </section>
  </>;
}

function StudioMiniThumb({ picture }: { picture: ViewerPic }) {
  const file = picture.file;
  const [src, setSrc] = useState<string | null>(file ? null : picture.url);

  useEffect(() => {
    if (!file) {
      setSrc(picture.url);
      return;
    }
    let alive = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    const attempt = (retriesLeft: number) => {
      void loadPicThumb(file.id, file.mime).then(url => {
        if (!alive) return;
        if (url || isPicGone(file.id) || retriesLeft <= 0) {
          setSrc(url);
        } else {
          retryTimer = setTimeout(() => attempt(retriesLeft - 1), 1200);
        }
      });
    };

    attempt(2);
    return () => {
      alive = false;
      if (retryTimer !== null) clearTimeout(retryTimer);
    };
  }, [file?.id, file?.mime, file ? "" : picture.url]);

  return <span className="cc-studio-mini-thumb">
    {src ? <img src={src} alt="" /> : <span className="cc-iter-wait" />}
  </span>;
}

function BackArrowIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M15 18l-6-6 6-6" />
  </svg>;
}

function NextArrowIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M9 18l6-6-6-6" />
  </svg>;
}

function SideBySideIcon() {
  return <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M12 4v16" />
  </svg>;
}

function MinimizeStudioIcon() {
  return <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="m7 9 5 5 5-5" />
    <path d="M5 19h14" />
  </svg>;
}

function ExpandStudioIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7" />
  </svg>;
}

function SwapPanesIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M17 4l4 4-4 4" />
    <path d="M3 8h18" />
    <path d="M7 20l-4-4 4-4" />
    <path d="M21 16H3" />
  </svg>;
}

function AddImageIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h7" />
    <path d="M16 5h6M19 2v6" />
    <circle cx="9" cy="9" r="1.8" />
    <path d="m21 16-3.4-3.4a1.8 1.8 0 0 0-2.5 0L6 21" />
  </svg>;
}

function StopSquareIcon() {
  return <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <rect x="5" y="5" width="14" height="14" rx="2.5" />
  </svg>;
}

function ResetZoomIcon() {
  return <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" />
  </svg>;
}

function LinkZoomIcon({ linked }: { linked: boolean }) {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M10 13a5 5 0 0 0 7.54.54l2.5-2.5a5 5 0 0 0-7.07-7.07l-1.5 1.5" />
    <path d="M14 11a5 5 0 0 0-7.54-.54l-2.5 2.5a5 5 0 0 0 7.07 7.07l1.5-1.5" />
    {!linked && <path d="M4 4l16 16" />}
  </svg>;
}

export function CompareSplitIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M12 2v20" />
    <path d="M8.5 10 6.5 12l2 2" />
    <path d="m15.5 10 2 2-2 2" />
  </svg>;
}

function MultiCompareIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M9 4v16M15 4v16" />
  </svg>;
}

function PinBoxIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="3" width="18" height="18" rx="3" strokeDasharray="4 2" />
    <circle cx="12" cy="12" r="3" />
  </svg>;
}

function ReuseMarksIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M4 9V6a2 2 0 0 1 2-2h3" />
    <path d="M15 4h3a2 2 0 0 1 2 2v3" />
    <path d="M4 15v3a2 2 0 0 0 2 2h3" />
    <path d="M14 15l-3 3 3 3" />
    <path d="M11 18h6a3 3 0 0 0 3-3v-1" />
  </svg>;
}

function LassoIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M7 18a8.5 6.5 0 1 0-3.2-5.1" strokeDasharray="4 2" />
    <circle cx="7" cy="18" r="2.5" />
    <path d="M7 20.5v2" />
  </svg>;
}

function UsedRegionFrameIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="4" y="4" width="16" height="16" rx="2.5" strokeDasharray="4 2.5" />
    <path d="M9 12h6M12 9v6" />
  </svg>;
}

function SidebarPanelIcon() {
  return <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M15 4v16" />
  </svg>;
}
