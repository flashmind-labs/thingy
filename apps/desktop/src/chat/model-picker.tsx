// The composer's Beep-style combined provider, model and thinking picker: one
// compact pill opening a three-column popover with providers on the left,
// searchable single-line models in the middle and thinking levels on the right.

import type { ImageEditModelOption } from "./image-edits-state.ts";
import { Fragment, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { Icon, providerMark } from "../ui/icons.tsx";
import { PANE } from "../bar/core.ts";
import { onShownChange } from "../ui/active.ts";
import { pushLayer } from "../ui/escape.ts";
import { dialogOpen } from "../ui/parts.ts";
import { commandKey, MOBILE } from "../ui/platform.ts";
import { Badge } from "../settings/model-badge.tsx";
import { takesThinking, type ProviderAuthStatus, type ListedModel } from "../settings/models-state.ts";
import {
  BAR_PICKER_MARGIN,
  BAR_PICKER_SIZE,
  chatModelHeading,
  chatModelRowKey,
  chatModelRows,
  chatModelRowValue,
  chatModelTooltip,
  initialPickerProvider,
  modelPillView,
  PICKER_SIZE,
  placeModelPicker,
  providerRailItems,
  samePickerPlacement,
  shortModelName,
  type ChatModelRow,
  type ModelPickerProvider,
  type PickerPlacement,
} from "./model-state.ts";
import { pickLabel, THINKING_PICKS, type ThinkingLevel } from "./thinking-state.ts";

function ProviderBadge({ provider }: { provider: ModelPickerProvider }) {
  const mark = providerMark(provider === "chat_gpt" ? "chatgpt" : "openrouter");
  return <span className="dmodel-rmk" aria-hidden="true">{mark ?? <Icon name="paneModel" />}</span>;
}

function Check() {
  return <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round"><path d="M5 12l5 5 9-10" /></svg>;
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
  modelOverride: string | null;
  setModelPick: (model: string | null) => void;
}

interface ConversationPicker extends PickerSelection {
  images?: never;
  providerAuth: ProviderAuthStatus | null;
  openUsage: (url: string) => void;
  all: readonly ListedModel[];
  defaultId: string;
  settingsThinking: ThinkingLevel;
  thinkingOverride: ThinkingLevel | null;
  setPick: (level: ThinkingLevel | null) => void;
}

interface ImagePicker extends PickerSelection {
  images: readonly ImageEditModelOption[];
}

export function ModelPicker(props: ConversationPicker | ImagePicker) {
  const { images, modelOverride, setModelPick } = props;
  const chat = props.images ? null : props;
  const all = chat?.all ?? [];
  const defaultId = chat?.defaultId ?? "";
  const providerAuth = chat?.providerAuth ?? null;
  const settingsThinking = chat?.settingsThinking ?? "off";
  const thinkingOverride = chat?.thinkingOverride ?? null;
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [provider, setProvider] = useState<ModelPickerProvider>("open_router");
  const [service, setService] = useState("");
  const [lit, setLit] = useState<Lit | null>(null);
  const [place, setPlace] = useState<PickerPlacement | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();

  const activeId = modelOverride ?? defaultId ?? "";
  const isDefaultModel = modelOverride === null || modelOverride === defaultId;
  const activeListed = useMemo(() => all.find(model => model.id === activeId) ?? bare(activeId), [all, activeId]);
  const defaultListed = useMemo(() => all.find(model => model.id === (defaultId ?? "")) ?? bare(defaultId ?? ""), [all, defaultId]);

  const rail = useMemo(() => providerRailItems(providerAuth, all), [providerAuth, all]);
  const activeImage = images?.find(item => item.id === modelOverride);
  const activeProviderLabel = images ? service : rail.find(item => item.id === provider)?.label ?? "Model";

  const activeThinking = thinkingOverride ?? settingsThinking;
  const isDefaultThinking = thinkingOverride === null;
  const reasons = !images && activeListed.reasoning !== false;

  // A search looks in every provider, so typing a name is enough to pick it.
  const scope = query.trim() ? undefined : provider;
  const { rows: chatRows, more } = useMemo(
    () => (open && !images && defaultId ? chatModelRows(all, defaultListed, query, scope) : { rows: [] as readonly ChatModelRow[], more: 0 }),
    [open, images, defaultId, all, defaultListed, query, scope],
  );
  const rows: readonly ChatModelRow[] = images ? images
    .filter(item => query.trim()
      ? item.label.toLowerCase().includes(query.trim().toLowerCase())
      : item.service === service)
    .map(item => ({ kind: "typed", id: item.id, label: item.label, thinking: null, note: "" })) : chatRows;
  const highlight = lit === null ? -1 : rows.findIndex(row => chatModelRowKey(row) === lit.key);
  const previewThinking = (rows[highlight] ?? rows[0])?.thinking ?? null;

  const initialPlace = (): PickerPlacement | null => {
    const pill = button.current;
    if (!pill) return null;
    const anchor = pill.getBoundingClientRect();
    return placeModelPicker(
      { top: anchor.top, left: anchor.left, width: anchor.width, height: anchor.height },
      images ? { ...SIZE, width: 490 } : SIZE,
      { width: window.innerWidth, height: window.innerHeight },
      MARGIN,
    );
  };

  const close = (refocus: "pill" | "ask" | "none") => {
    setOpen(false);
    setQuery("");
    setLit(null);
    setPlace(null);
    if (refocus === "pill") button.current?.focus();
    else if (refocus === "ask" && !MOBILE) {
      const ask = document.getElementById("ask");
      if (ask instanceof HTMLElement) ask.focus();
      else button.current?.focus();
    }
  };

  const openWith = (initialQuery: string) => {
    if (images) setService(activeImage?.service ?? images[0]?.service ?? "");
    else setProvider(initialPickerProvider(activeId, rail));
    setQuery(initialQuery);
    setLit(null);
    setPlace(initialPlace());
    setOpen(true);
  };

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
    const shortcut = (event: globalThis.KeyboardEvent) => {
      if (!commandKey(event) || !event.shiftKey || event.altKey || event.isComposing || event.key.toLowerCase() !== "m") return;
      if (dialogOpen() || !button.current?.getClientRects().length) return;
      event.preventDefault();
      if (event.repeat) return;
      toggleShortcut.current();
    };
    document.addEventListener("keydown", shortcut);
    return () => document.removeEventListener("keydown", shortcut);
  }, []);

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
    switch (row.kind) {
      case "default": return isDefaultModel;
      case "listed": return !isDefaultModel && activeId === row.model.id;
      case "typed": return !isDefaultModel && activeId === row.id;
    }
  };

  const pickRow = (row: ChatModelRow) => {
    setModelPick(chatModelRowValue(row));
    if (row.thinking !== null) chat?.setPick(row.thinking);
    close("ask");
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
        if (row) pickRow(row);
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

  const pill = modelPillView(images ? activeImage?.label ?? "Auto image model" : shortModelName(activeListed.name), !isDefaultModel, activeThinking, !isDefaultThinking, reasons);
  const thinkingChoices = THINKING_PICKS.filter(choice => takesThinking(activeListed, choice.pick) || choice.pick === activeThinking);
  const dialogStyle: CSSProperties | undefined = place
    ? {
      top: `${place.top}px`,
      left: `${place.left}px`,
      width: `${place.width}px`,
      ...(place.maxHeight === null ? {} : { "--pick-h": `${place.maxHeight}px` } as CSSProperties),
    }
    : undefined;

  return <div className="dmodel" ref={root}>
    <button
      ref={button}
      type="button"
      id="modelAsk"
      className="dmodel-pill"
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={pill.ariaLabel}
      title={images ? "Choose an image editing model" : pill.title}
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
      <Badge id={activeId} />
      <span className={pill.modelPicked ? "dmodel-lbl picked" : "dmodel-lbl"}>{pill.modelText}</span>
      {pill.thinkingText && <small className={pill.thinkingPicked ? "dmodel-tlbl picked" : "dmodel-tlbl"}>{pill.thinkingText}</small>}
      <Icon name="caretDown" size={12} />
    </button>

    {open && <div
      ref={dialog}
      className="dmodel-pick"
      role="dialog"
      aria-label={images ? "Image editing model" : "Provider, model and thinking"}
      style={images ? { ...dialogStyle, gridTemplateColumns: "132px minmax(0, 1fr)" } : dialogStyle}
      data-keeps-escape=""
      onKeyDown={onDialogKeyDown}
    >
      <div className="dmodel-rail" role="group" aria-label="Provider">
        {images ? Array.from(new Set(images.map(item => item.service)), name => <button
          key={name} type="button" aria-pressed={service === name}
          onClick={() => { setService(name); setQuery(""); setLit(null); search.current?.focus(); }}
        >
          <span className="dmodel-rmk">{providerMark(name.toLowerCase()) ?? <Icon name="paneModel" />}</span>
          <span className="dmodel-rname">{name}</span>
        </button>) : rail.map(item => <button
          key={item.id}
          type="button"
          data-provider={item.id}
          aria-pressed={item.id === provider}
          title={item.enabled ? item.label : `${item.label} (not connected)`}
          disabled={!item.enabled}
          onClick={() => selectProvider(item.id)}
        >
          <ProviderBadge provider={item.id} />
          <span className="dmodel-rname">{item.label}</span>
        </button>)}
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
            placeholder={`Search ${activeProviderLabel} models…`}
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={event => { setQuery(event.currentTarget.value); setLit(null); }}
            onKeyDown={onSearchKeyDown}
          />
        </div>
        <div className="dmodel-rows" role="listbox" id={listId} ref={list} aria-label="Model for this turn">
          {rows.map((row, index) => {
            const key = chatModelRowKey(row);
            const heading = images ? null : chatModelHeading(rows, index, query, scope);
            const active = isSelectedRow(row);
            const hi = index === highlight;
            const badgeId = row.kind === "default" ? row.model : row.kind === "listed" ? row.model.id : row.id;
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
                onClick={() => pickRow(row)}
              >
                <Badge id={badgeId} />
                <span className="dmodel-rlbl">{row.label}</span>
                {row.note && <small>{row.note}</small>}
                {active && <span className="dmodel-chk" aria-hidden="true"><Check /></span>}
              </button>
            </Fragment>;
          })}
          {!rows.length && <p className="dmodel-none" role="status">
            {images ? "No matching image models." : provider === "chat_gpt"
              ? "No ChatGPT model matches. Type openai:<model> to use it anyway."
              : "No OpenRouter model matches. Type vendor/model to use it anyway."}
          </p>}
          {provider === "chat_gpt" && providerAuth?.chatgpt_connected && <p className="dmodel-none">
            Using ChatGPT plan · <button type="button" className="dlink" onClick={() => chat?.openUsage(providerAuth.chatgpt_usage_url)}>Manage usage</button>
          </p>}
          {more > 0 && <p className="dmodel-none" role="status">{more} more: keep typing to narrow.</p>}
        </div>
      </div>

      {!images && <div className="dmodel-think" role="radiogroup" aria-label="Thinking">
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
        <span><kbd>esc</kbd>close</span>
      </div>
    </div>}
  </div>;
}
