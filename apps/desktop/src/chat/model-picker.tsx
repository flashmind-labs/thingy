// The composer's Beep-style combined provider, model and thinking picker: one
// compact pill opening a three-column popover with providers on the left,
// searchable single-line models in the middle and thinking levels on the right.

import { MAX_COMPARE_MODELS, shortModelLabel, toggleCompareModel, type ImageEditModelOption } from "./image-edits-state.ts";
import { Fragment, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { Icon, providerMark } from "../ui/icons.tsx";
import { PANE } from "../bar/core.ts";
import { onShownChange } from "../ui/active.ts";
import { pushLayer } from "../ui/escape.ts";
import { dialogOpen } from "../ui/parts.ts";
import { commandKey, MOBILE } from "../ui/platform.ts";
import { Badge, Logo } from "../settings/model-badge.tsx";
import { formatMediaPrice, takesThinking, type ProviderAuthStatus, type ListedModel, type MediaModelPrice, type ServerKeysStatus, DIRECT_CHAT_SERVICES } from "../settings/models-state.ts";
import {
  BAR_PICKER_MARGIN,
  BAR_PICKER_SIZE,
  chatModelHeading,
  chatModelRowKey,
  chatModelRows,
  chatModelRowValue,
  chatModelTooltip,
  findMediaPrice,
  initialPickerProvider,
  modelPillView,
  onlyThinking,
  PICKER_SIZE,
  placeModelPicker,
  providerRailItems,
  samePickerPlacement,
  shortModelName,
  type ChatModelRow,
  type ImagePromptModelOption,
  type MediaPromptPick,
  type ModelPickerProvider,
  type PickerPlacement,
  type VideoPromptModelOption,
} from "./model-state.ts";
import { pickLabel, THINKING_PICKS, type ThinkingLevel } from "./thinking-state.ts";

function ProviderBadge({ provider }: { provider: ModelPickerProvider }) {
  if (provider === "images") return <span className="dmodel-rmk" aria-hidden="true"><Icon name="image" size={15} /></span>;
  if (provider === "video") return <span className="dmodel-rmk" aria-hidden="true"><Icon name="video" size={15} /></span>;
  if (provider === "grok") return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="xai" /></span>;
  if (provider === "mistral" || provider === "venice" || provider === "zai" || provider === "xai") return <span className="dmodel-rmk" aria-hidden="true"><Logo logo={provider} /></span>;
  const mark = providerMark(provider === "chat_gpt" ? "chatgpt" : "openrouter");
  return <span className="dmodel-rmk" aria-hidden="true">{mark ?? <Icon name="paneModel" />}</span>;
}

function ServiceBadge({ service }: { service: string }) {
  switch (service) {
    case "OpenRouter": return <span className="dmodel-rmk" aria-hidden="true">{providerMark("openrouter") ?? <Icon name="paneModel" />}</span>;
    case "OpenAI": return <span className="dmodel-rmk" aria-hidden="true">{providerMark("chatgpt") ?? <Icon name="paneModel" />}</span>;
    case "Google AI": return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="gemini" /></span>;
    case "fal": return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="fal" /></span>;
    case "Venice": return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="venice" /></span>;
    case "Kling": return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="kling" /></span>;
    case "Grok plan":
    case "xAI": return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="xai" /></span>;
    case "Z.ai": return <span className="dmodel-rmk" aria-hidden="true"><Logo logo="zai" /></span>;
    default: return <span className="dmodel-rmk" aria-hidden="true">{providerMark(service.toLowerCase()) ?? <Icon name="paneModel" />}</span>;
  }
}

function Check() {
  return <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round"><path d="M5 12l5 5 9-10" /></svg>;
}

function CompareColumnsIcon() {
  return <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M9 4v16M15 4v16" />
  </svg>;
}

export function bare(id: string): ListedModel {
  return { id, name: id, context_length: null, input_price: null, output_price: null, images: false, audio: false, suggested: true, first_token_ms: null, reasoning: null };
}

const SIZE = PANE ? PICKER_SIZE : BAR_PICKER_SIZE;
const MARGIN = PANE ? undefined : BAR_PICKER_MARGIN;

interface Lit {
  readonly key: string;
  readonly by: "keys" | "pointer";
}

interface PickerSelection {
  pillId?: string;
  modelOverride: string | null;
  setModelPick: (model: string | null) => void;
}

interface ConversationPicker extends PickerSelection {
  images?: never;
  providerAuth: ProviderAuthStatus | null;
  serverKeys?: ServerKeysStatus | null;
  imageModels?: readonly ImagePromptModelOption[];
  videoModels?: readonly VideoPromptModelOption[];
  mediaPrices?: readonly MediaModelPrice[];
  mediaPick?: MediaPromptPick | null;
  setMediaPick?: (pick: MediaPromptPick | null) => void;
  openUsage: (url: string) => void;
  all: readonly ListedModel[];
  defaultId: string;
  settingsThinking: ThinkingLevel;
  thinkingOverride: ThinkingLevel | null;
  setPick: (level: ThinkingLevel | null) => void;
}

interface ImagePicker extends PickerSelection {
  images: readonly ImageEditModelOption[];
  mediaPrices?: readonly MediaModelPrice[];
  dialogLabel?: string;
  searchPlaceholder?: string;
  openRequest?: number;
  onPickForRetry?: (model: string | null) => void;
  onCancelRetry?: () => void;
  compareModels?: readonly string[];
  setCompareModels?: (models: readonly string[]) => void;
}

export function ModelPicker(props: ConversationPicker | ImagePicker) {
  const { images, modelOverride, setModelPick, pillId = "modelAsk" } = props;
  const imageProps = props.images ? props : null;
  const mediaPrices = props.mediaPrices ?? [];
  const chat = props.images ? null : props;
  const all = chat?.all ?? [];
  const defaultId = chat?.defaultId ?? "";
  const providerAuth = chat?.providerAuth ?? null;
  const serverKeys = chat?.serverKeys ?? null;
  const imageModels = chat?.imageModels ?? [];
  const videoModels = chat?.videoModels ?? [];
  const allowMedia = Boolean(chat?.setMediaPick);
  const mediaPick = !images ? (chat?.mediaPick ?? null) : null;
  const settingsThinking = chat?.settingsThinking ?? "off";
  const thinkingOverride = chat?.thinkingOverride ?? null;
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [provider, setProvider] = useState<ModelPickerProvider>("open_router");
  const [service, setService] = useState("");
  const [lit, setLit] = useState<Lit | null>(null);
  const [place, setPlace] = useState<PickerPlacement | null>(null);
  const [compareMode, setCompareMode] = useState(false);
  const canCompare = Boolean(
    imageProps
      && !imageProps.onPickForRetry
      && imageProps.compareModels !== undefined
      && imageProps.setCompareModels !== undefined,
  );
  const compareModels = canCompare ? (imageProps?.compareModels ?? []) : [];
  const multiActive = canCompare && (compareMode || compareModels.length >= 2);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();

  const activeId = modelOverride ?? defaultId ?? "";
  const isDefaultModel = images
    ? modelOverride === null || modelOverride === ""
    : modelOverride === null || modelOverride === defaultId;
  const activeListed = useMemo(() => all.find(model => model.id === activeId) ?? bare(activeId), [all, activeId]);
  const defaultListed = useMemo(() => all.find(model => model.id === (defaultId ?? "")) ?? bare(defaultId ?? ""), [all, defaultId]);

  const rail = useMemo(
    () => {
      const base = providerRailItems(providerAuth, all, serverKeys, mediaPick, allowMedia);
      if (!allowMedia || (imageModels.length === 0 && videoModels.length === 0)) return base;
      return base.map(item => {
        if (item.id === "images" && imageModels.length > 0) return { ...item, enabled: true };
        if (item.id === "video" && videoModels.length > 0) return { ...item, enabled: true };
        return item;
      });
    },
    [providerAuth, all, serverKeys, mediaPick, allowMedia, imageModels.length, videoModels.length],
  );
  const activeImage = images?.find(item => item.id === modelOverride);
  const activeProviderLabel = images ? service : rail.find(item => item.id === provider)?.label ?? "Model";

  const activeThinking = thinkingOverride ?? settingsThinking;
  const isDefaultThinking = thinkingOverride === null;
  const reasons = !images && Boolean(activeId) && activeListed.reasoning !== false;
  const twoColumn = Boolean(images) || provider === "images" || provider === "video";

  // A search looks in every provider, so typing a name is enough to pick it.
  // A thinking level alone stays in the provider shown.
  const scope = !query.trim() || (onlyThinking(query) && !twoColumn) ? provider : undefined;
  const activeChatShort = activeId ? shortModelName(activeListed.name) : "Chat";
  const { rows: chatRows, more } = useMemo(
    () => (open && !images && (defaultId || videoModels.length > 0 || imageModels.length > 0)
      ? chatModelRows(all, defaultListed, query, scope, { imageModels, videoModels, mediaPrices, activeChatLabel: activeChatShort, activeModel: isDefaultModel ? undefined : activeListed })
      : { rows: [] as readonly ChatModelRow[], more: 0 }),
    [open, images, defaultId, videoModels, imageModels, mediaPrices, all, defaultListed, query, scope, activeChatShort, isDefaultModel, activeListed],
  );
  const rawImageQuery = query.trim();
  const trimmedImageQuery = rawImageQuery.toLowerCase();
  const rows: readonly ChatModelRow[] = useMemo(() => {
    if (!images) return chatRows;
    const autoMatches = !trimmedImageQuery || "auto default".includes(trimmedImageQuery);
    const autoRow: ChatModelRow[] = autoMatches
      ? [{ kind: "default", model: "", label: "Auto", thinking: null, note: "Default" }]
      : [];
    const listed: ChatModelRow[] = [...images]
      .filter(item => trimmedImageQuery
        ? `${item.label} ${item.service} ${item.id}`.toLowerCase().includes(trimmedImageQuery)
        : item.service === service)
      .sort((a, b) => {
        if (!trimmedImageQuery) return 0;
        const aExact = a.label.toLowerCase() === trimmedImageQuery ? 0 : 1;
        const bExact = b.label.toLowerCase() === trimmedImageQuery ? 0 : 1;
        if (aExact !== bExact) return aExact - bExact;
        const aService = a.service === service ? 0 : 1;
        const bService = b.service === service ? 0 : 1;
        return aService - bService;
      })
      .map(item => {
        const cost = formatMediaPrice(findMediaPrice(mediaPrices, item.id, "image"));
        const note = trimmedImageQuery ? [cost, item.service].filter(Boolean).join(" · ") : cost;
        return { kind: "typed", id: item.id, label: item.label, thinking: null, note };
      });
    const hasExactCustom = rawImageQuery.includes(":") && !images.some(item => item.id.toLowerCase() === trimmedImageQuery);
    const customRow: ChatModelRow[] = hasExactCustom
      ? [{ kind: "typed", id: rawImageQuery, label: rawImageQuery, thinking: null, note: "Custom" }]
      : [];
    return [...autoRow, ...listed, ...customRow];
  }, [images, chatRows, trimmedImageQuery, rawImageQuery, service, mediaPrices]);
  const highlight = lit === null ? -1 : rows.findIndex(row => chatModelRowKey(row) === lit.key);
  const previewThinking = (rows[highlight] ?? rows[0])?.thinking ?? null;

  const initialPlace = (compact: boolean): PickerPlacement | null => {
    const pill = button.current;
    if (!pill) return null;
    const anchor = pill.getBoundingClientRect();
    return placeModelPicker(
      { top: anchor.top, left: anchor.left, width: anchor.width, height: anchor.height },
      compact ? { ...SIZE, width: 490 } : SIZE,
      { width: window.innerWidth, height: window.innerHeight },
      MARGIN,
    );
  };

  const close = (refocus: "pill" | "ask" | "none", picked = false) => {
    setOpen(false);
    setQuery("");
    setLit(null);
    setPlace(null);
    if (!picked) imageProps?.onCancelRetry?.();
    if (refocus === "pill" || (images && refocus === "ask")) button.current?.focus();
    else if (refocus === "ask" && !MOBILE) {
      const ask = document.getElementById("ask");
      if (ask instanceof HTMLElement) ask.focus();
      else button.current?.focus();
    }
  };

  const openWith = (initialQuery: string) => {
    const nextProvider = initialPickerProvider(activeId, rail, mediaPick);
    if (images) setService(activeImage?.service ?? images[0]?.service ?? "");
    else setProvider(nextProvider);
    if (canCompare) setCompareMode(compareModels.length >= 2);
    setQuery(initialQuery);
    setLit(null);
    setPlace(initialPlace(Boolean(images) || nextProvider === "images" || nextProvider === "video"));
    setOpen(true);
  };

  const lastOpenReq = useRef(0);
  useEffect(() => {
    const req = imageProps?.openRequest ?? 0;
    if (req > 0 && req !== lastOpenReq.current) {
      lastOpenReq.current = req;
      openWith("");
    }
  }, [imageProps?.openRequest]);

  const toggleShortcut = useRef<() => void>(() => {});
  toggleShortcut.current = () => {
    if (open) close("ask");
    else openWith("");
  };

  // The bar, hidden with the picker open, shows again without it.
  const closeOpen = useRef<() => void>(() => {});
  closeOpen.current = () => { if (open) close("none"); };
  useEffect(() => {
    if (PANE) return;
    return onShownChange(shown => { if (!shown) closeOpen.current(); });
  }, []);

  // ⇧⌘M opens and closes the picker from anywhere the composer shows.
  useEffect(() => {
    if (images) return;
    const shortcut = (event: globalThis.KeyboardEvent) => {
      if (!commandKey(event) || !event.shiftKey || event.altKey || event.isComposing || event.key.toLowerCase() !== "m") return;
      if (dialogOpen() || !button.current?.getClientRects().length) return;
      event.preventDefault();
      if (event.repeat) return;
      toggleShortcut.current();
    };
    document.addEventListener("keydown", shortcut);
    return () => document.removeEventListener("keydown", shortcut);
  }, [Boolean(images)]);

  useLayoutEffect(() => {
    if (!open) return;
    if (!MOBILE) search.current?.focus({ preventScroll: true });
  }, [open]);

  useLayoutEffect(() => {
    if (!open) return;
    const position = () => {
      const pill = button.current, box = dialog.current;
      if (!pill || !box) return;
      const anchor = pill.getBoundingClientRect();
      // Cut to fit, it says nothing of the height it wants once the view grows, as the bar does.
      const cut = box.style.getPropertyValue("--pick-h") !== "";
      const width = box.offsetWidth || SIZE.width;
      const height = cut ? SIZE.height : Math.min(box.offsetHeight || SIZE.height, SIZE.height);
      const next = placeModelPicker(
        { top: anchor.top, left: anchor.left, width: anchor.width, height: anchor.height },
        { width, height },
        { width: window.innerWidth, height: window.innerHeight },
        MARGIN,
      );
      setPlace(prev => (samePickerPlacement(prev, next) ? prev : next));
    };
    position();
    window.addEventListener("resize", position);
    window.addEventListener("scroll", position, true);
    return () => {
      window.removeEventListener("resize", position);
      window.removeEventListener("scroll", position, true);
    };
  }, [open, provider, rows.length]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) close("none");
    };
    document.addEventListener("pointerdown", outside);
    const pop = pushLayer(() => close("ask"));
    return () => {
      document.removeEventListener("pointerdown", outside);
      pop();
    };
  }, [open]);

  useEffect(() => {
    if (!open || lit?.by !== "keys" || highlight < 0) return;
    list.current?.querySelector<HTMLElement>(`[data-index="${highlight}"]`)?.scrollIntoView({ block: "nearest" });
  }, [highlight, lit, open]);

  const isSelectedRow = (row: ChatModelRow): boolean => {
    if (row.thinking !== null) return false;
    if (row.kind === "image") return mediaPick?.kind === "image" && mediaPick.id === row.id;
    if (row.kind === "video") return mediaPick?.kind === "video" && mediaPick.id === row.id;
    if (row.kind === "normal_chat") return mediaPick === null;
    if (mediaPick !== null) return false;
    if (canCompare && compareModels.length > 0) {
      switch (row.kind) {
        case "default": return false;
        case "listed": return compareModels.includes(row.model.id);
        case "typed": return compareModels.includes(row.id);
      }
    }
    switch (row.kind) {
      case "default": return isDefaultModel;
      case "listed": return !isDefaultModel && activeId === row.model.id;
      case "typed": return !isDefaultModel && activeId === row.id;
    }
  };

  const pickRow = (row: ChatModelRow, shiftHeld = false) => {
    if (row.kind === "image") {
      const label = row.label.startsWith("Use ") ? row.id : row.label;
      chat?.setMediaPick?.({ kind: "image", id: row.id, label });
      close("ask", true);
      return;
    }
    if (row.kind === "video") {
      const label = row.label.startsWith("Use ") ? row.id : row.label;
      chat?.setMediaPick?.({ kind: "video", id: row.id, label });
      close("ask", true);
      return;
    }
    if (row.kind === "normal_chat") {
      chat?.setMediaPick?.(null);
      close("ask", true);
      return;
    }
    const chosen = chatModelRowValue(row);
    if (imageProps?.onPickForRetry) {
      imageProps.onPickForRetry(chosen);
      close("ask", true);
      return;
    }
    if (canCompare && (multiActive || shiftHeld)) {
      if (!chosen) {
        setCompareMode(false);
        setModelPick(null);
        close("ask", true);
        return;
      }
      setCompareMode(true);
      const base = compareModels.length > 0
        ? compareModels
        : (modelOverride ? [modelOverride] : []);
      const next = toggleCompareModel(base, chosen);
      imageProps?.setCompareModels?.(next);
      if (!MOBILE) search.current?.focus({ preventScroll: true });
      return;
    }
    chat?.setMediaPick?.(null);
    setModelPick(chosen);
    if (row.thinking !== null) chat?.setPick(row.thinking);
    close("ask", true);
  };

  const pickThinkingLevel = (level: ThinkingLevel | null) => {
    chat?.setPick(level);
  };

  const selectProvider = (next: ModelPickerProvider) => {
    setProvider(next);
    setLit(null);
    search.current?.focus();
  };

  const move = (index: number) => {
    const row = rows[index];
    if (row) setLit({ key: chatModelRowKey(row), by: "keys" });
  };

  const onSearchKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const last = rows.length - 1;
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        if (last >= 0) move(highlight < 0 ? 0 : Math.min(highlight + 1, last));
        break;
      case "ArrowUp":
        event.preventDefault();
        if (last >= 0) move(highlight <= 0 ? 0 : highlight - 1);
        break;
      case "Home":
        event.preventDefault();
        if (last >= 0) move(0);
        break;
      case "End":
        event.preventDefault();
        if (last >= 0) move(last);
        break;
      case "Enter": {
        if (event.metaKey) return;
        event.preventDefault();
        const row = rows[highlight] ?? rows[0];
        if (row) pickRow(row, event.shiftKey);
        break;
      }
    }
  };

  const onDialogKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close("ask");
    }
  };

  const comparePrimaryId = canCompare && compareModels.length >= 2 ? compareModels[0] : null;
  const comparePrimaryLabel = comparePrimaryId
    ? (images?.find(item => item.id === comparePrimaryId)?.label ?? shortModelLabel(comparePrimaryId) ?? comparePrimaryId)
    : null;
  const comparePillText = comparePrimaryLabel && compareModels.length >= 2
    ? `${comparePrimaryLabel} + ${compareModels.length - 1}`
    : null;
  const comparePillTitle = canCompare && compareModels.length >= 2
    ? `Comparing ${compareModels.length} models: ${compareModels.map(id => images?.find(item => item.id === id)?.label ?? shortModelLabel(id) ?? id).join(", ")}`
    : null;

  const pill = mediaPick
    ? {
      modelText: mediaPick.label,
      modelPicked: true,
      thinkingText: mediaPick.kind === "video" ? "Video" : "Image",
      thinkingPicked: true,
      ariaLabel: `${mediaPick.kind === "video" ? "Video" : "Image"} model: ${mediaPick.label}`,
      title: mediaPick.kind === "video"
        ? `${mediaPick.label} video generation selected for this prompt`
        : `${mediaPick.label} image generation selected for this prompt`,
    }
    : modelPillView(
      images
        ? (comparePillText ?? (isDefaultModel ? "Auto" : (activeImage?.label ?? shortModelLabel(modelOverride) ?? modelOverride ?? "Auto")))
        : activeChatShort,
      comparePillText !== null || !isDefaultModel,
      activeThinking,
      !isDefaultThinking,
      reasons,
    );
  const pillBadgeId = mediaPick ? mediaPick.id : (comparePrimaryId ?? activeId);
  const thinkingChoices = THINKING_PICKS.filter(choice => takesThinking(activeListed, choice.pick) || choice.pick === activeThinking);
  const dialogStyle: CSSProperties | undefined = place
    ? {
      top: `${place.top}px`,
      left: `${place.left}px`,
      width: `${place.width}px`,
      ...(place.maxHeight === null ? {} : { "--pick-h": `${place.maxHeight}px` } as CSSProperties),
    }
    : undefined;

  return <div className="dmodel" data-media={mediaPick?.kind} data-video={mediaPick?.kind === "video" ? "" : undefined} ref={root}>
    <button
      ref={button}
      type="button"
      id={pillId}
      className="dmodel-pill"
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={pill.ariaLabel}
      title={comparePillTitle ?? (images ? "Choose an image editing model" : pill.title)}
      onClick={() => (open ? close("pill") : openWith(""))}
      onKeyDown={event => {
        if (event.key === "ArrowDown" || event.key === "ArrowUp" || event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          openWith("");
        } else if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey) {
          event.preventDefault();
          openWith(event.key);
        }
      }}
    >
      <Badge id={pillBadgeId} />
      <span className={pill.modelPicked ? "dmodel-lbl picked" : "dmodel-lbl"}>{pill.modelText}</span>
      {pill.thinkingText && <small className={pill.thinkingPicked ? "dmodel-tlbl picked" : "dmodel-tlbl"}>{pill.thinkingText}</small>}
      <Icon name="caretDown" size={12} />
    </button>
    {mediaPick && <button
      type="button"
      id={mediaPick.kind === "video" ? "clearVideoAsk" : "clearImageAsk"}
      className="dmodel-clear"
      aria-label={mediaPick.kind === "video" ? `Clear ${mediaPick.label} video` : `Clear ${mediaPick.label} image`}
      title={mediaPick.kind === "video" ? `Clear ${mediaPick.label} video and return to normal chat` : `Clear ${mediaPick.label} image and return to normal chat`}
      onMouseDown={event => event.preventDefault()}
      onClick={() => {
        chat?.setMediaPick?.(null);
        if (!MOBILE) document.getElementById("ask")?.focus();
      }}
    >
      <Icon name="close" size={11} />
    </button>}

    {open && <div
      ref={dialog}
      className="dmodel-pick"
      role="dialog"
      aria-label={imageProps?.dialogLabel ?? (images ? "Image editing model" : "Provider, model and thinking")}
      style={twoColumn ? { ...dialogStyle, gridTemplateColumns: "132px minmax(0, 1fr)" } : dialogStyle}
      data-keeps-escape=""
      onKeyDown={onDialogKeyDown}
    >
      <div className="dmodel-rail" role="group" aria-label="Provider">
        {images ? Array.from(new Set(images.map(item => item.service)), name => <button
          key={name} type="button" aria-pressed={service === name}
          onClick={() => { setService(name); setQuery(""); setLit(null); search.current?.focus(); }}
        >
          <ServiceBadge service={name} />
          <span className="dmodel-rname">{name}</span>
        </button>) : rail.map((item, index) => <Fragment key={item.id}>
          {index > 0 && rail[index - 1]?.section !== item.section && <div className="dmodel-sep" role="separator" />}
          <button
            type="button"
            data-provider={item.id}
            aria-pressed={item.id === provider}
            title={item.enabled ? item.label : `${item.label} (not connected)`}
            disabled={!item.enabled}
            onClick={() => selectProvider(item.id)}
          >
            <ProviderBadge provider={item.id} />
            <span className="dmodel-rname">{item.label}</span>
          </button>
        </Fragment>)}
      </div>

      <div className="dmodel-list">
        <div className="dmodel-find">
          <input
            ref={search}
            type="text"
            role="combobox"
            className="dmodel-search"
            aria-label="Search models"
            aria-expanded="true"
            aria-controls={listId}
            aria-autocomplete="list"
            aria-activedescendant={highlight >= 0 ? `${listId}-${highlight}` : undefined}
            placeholder={imageProps?.searchPlaceholder ?? `Search ${activeProviderLabel} models…`}
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={event => { setQuery(event.currentTarget.value); setLit(null); }}
            onKeyDown={onSearchKeyDown}
          />
          {canCompare && <button
            type="button"
            className="dmodel-cmp-btn"
            data-picker="compare-toggle"
            aria-label="Compare models (up to 3)"
            aria-pressed={multiActive}
            title={multiActive
              ? `Compare mode on (${compareModels.length}/${MAX_COMPARE_MODELS} models) · click for single model`
              : "Compare up to 3 models concurrently (or Shift+click)"}
            onMouseDown={event => event.preventDefault()}
            onClick={() => {
              if (multiActive) {
                setCompareMode(false);
                const primary = compareModels[0] ?? modelOverride ?? null;
                setModelPick(primary);
              } else {
                setCompareMode(true);
                if (compareModels.length === 0 && modelOverride) {
                  imageProps?.setCompareModels?.([modelOverride]);
                }
              }
              search.current?.focus();
            }}
          >
            <CompareColumnsIcon />
            {compareModels.length > 1 && <span>{`${compareModels.length}/${MAX_COMPARE_MODELS}`}</span>}
          </button>}
        </div>
        <div className="dmodel-rows" role="listbox" id={listId} ref={list} aria-label="Model for this turn">
          {rows.map((row, index) => {
            const key = chatModelRowKey(row);
            const heading = images ? null : chatModelHeading(rows, index, query, scope);
            const active = isSelectedRow(row);
            const hi = index === highlight;
            const badgeId = row.kind === "default" || row.kind === "normal_chat" ? row.model : row.kind === "listed" ? row.model.id : row.id;
            return <Fragment key={key}>
              {heading && <div className="dmodel-group" role="presentation">{heading}</div>}
              <button
                type="button"
                id={`${listId}-${index}`}
                data-index={index}
                role="option"
                tabIndex={-1}
                aria-selected={active}
                title={images ? row.label : chatModelTooltip(row)}
                className={`dmodel-row${active ? " on" : ""}${hi ? " hi" : ""}`}
                onMouseMove={event => {
                  if (index !== highlight && (event.movementX || event.movementY)) setLit({ key, by: "pointer" });
                }}
                onMouseDown={event => event.preventDefault()}
                onClick={event => pickRow(row, event.shiftKey)}
              >
                <Badge id={badgeId} />
                <span className="dmodel-rlbl">{row.label}</span>
                {row.note && <small>{row.note}</small>}
                {active && <span className="dmodel-chk" aria-hidden="true"><Check /></span>}
              </button>
            </Fragment>;
          })}
          {!rows.length && <p className="dmodel-none" role="status">
            {images ? "No image model matches. Type service:model to use it anyway." : provider === "images"
              ? "No image model matches. Type service:model to use it anyway."
              : provider === "video"
                ? "No video model matches. Type service:model to use it anyway."
                : provider === "chat_gpt"
                  ? "No ChatGPT model matches. Type openai:<model> to use it anyway."
                  : provider === "grok"
                    ? "No Grok model matches. Type grok:<model> to use it anyway."
                  : DIRECT_CHAT_SERVICES.some(direct => direct.service === provider)
                    ? "No model matches."
                    : "No OpenRouter model matches. Type vendor/model to use it anyway."}
          </p>}
          {provider === "chat_gpt" && providerAuth?.chatgpt_connected && <p className="dmodel-none">
            Using ChatGPT plan · <button type="button" className="dlink" onClick={() => chat?.openUsage(providerAuth.chatgpt_usage_url)}>Manage usage</button>
          </p>}
          {more > 0 && <p className="dmodel-none" role="status">{more} more: keep typing to narrow.</p>}
        </div>
      </div>

      {!twoColumn && <div className="dmodel-think" role="radiogroup" aria-label="Thinking">
        <h5>Thinking</h5>
        <button
          type="button"
          role="radio"
          aria-checked={isDefaultThinking}
          className={isDefaultThinking ? "on" : ""}
          onClick={() => pickThinkingLevel(null)}
        >
          <span className="dmodel-tl">Default</span>
          <small>{pickLabel(settingsThinking)}</small>
          {isDefaultThinking && <span className="dmodel-chk" aria-hidden="true"><Check /></span>}
        </button>
        {thinkingChoices.map(choice => {
          const active = !isDefaultThinking && activeThinking === choice.pick;
          const preview = previewThinking === choice.pick;
          return <button
            key={choice.pick}
            type="button"
            role="radio"
            aria-checked={active}
            className={active ? "on" : preview ? "hi" : ""}
            title={choice.hint}
            onClick={() => pickThinkingLevel(choice.pick)}
          >
            <span className="dmodel-tl">{choice.label}</span>
            {active && <span className="dmodel-chk" aria-hidden="true"><Check /></span>}
          </button>;
        })}
        {!reasons && <p className="dmodel-none">This model does not support thinking.</p>}
      </div>}

      <div className="dmodel-foot" aria-hidden="true">
        <span><kbd>↑</kbd><kbd>↓</kbd>move</span>
        <span><kbd><Icon name="ret" size={11} /></kbd>choose</span>
        {canCompare && <span><kbd>⇧</kbd>click compare</span>}
        <span><kbd>esc</kbd>close</span>
      </div>
    </div>}
  </div>;
}
