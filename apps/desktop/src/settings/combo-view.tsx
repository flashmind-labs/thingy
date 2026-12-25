import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { Icon } from "../ui/icons.tsx";
import { useLayer } from "../ui/parts.ts";
import { MOBILE } from "../ui/platform.ts";

/// What a pick does to the panel: closes it, or keeps it open for more picks.
export type ComboAfterPick = "close" | "stay";

/// The options a search shows, and a note under them (none: null).
export interface ComboResults<T> {
  options: readonly T[];
  note: ReactNode;
}

export interface ComboProps<T> {
  id: string;
  /// The field's accessible name.
  label: string;
  /// What the field shows, before its caret.
  field: ReactNode;
  /// The listbox's name, and the search box's.
  listLabel: string;
  searchLabel: string;
  placeholder: string;
  locked: boolean;
  /// Several options may be selected at once.
  multiple: boolean;
  /// A modifier class for the field and panel, such as "dcombo-narrow"; null for none.
  size: string | null;
  search(query: string): ComboResults<T>;
  optionKey(option: T): string;
  selected(option: T): boolean;
  /// One option's row after its check mark.
  row(option: T): ReactNode;
  /// A heading drawn above the option at `index`; null for none.
  heading(options: readonly T[], index: number, query: string): string | null;
  pick(option: T): ComboAfterPick;
  /// Controls between the search box and the options; none: null.
  toolbar: ReactNode;
  /// An option that is shown and cannot be picked; null when every one can.
  disabled: ((option: T) => boolean) | null;
}

/// A searchable dropdown: the current choice, and on open a search box over the
/// options, each with a check mark when selected. Arrows move, Enter picks, Escape closes.
export function Combo<T>(p: ComboProps<T>) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();
  const panel = useRef<HTMLDivElement>(null);
  const place = usePlacement(open, button, panel);
  const { options, note } = open ? p.search(query) : EMPTY_RESULTS;

  const close = (refocus: boolean) => {
    setOpen(false);
    setQuery("");
    if (refocus) button.current?.focus();
  };
  const choose = (option: T) => {
    if (p.disabled?.(option)) return;
    if (p.pick(option) === "close") close(true);
  };
  const show = (text: string) => {
    setQuery(text);
    const at = p.search(text).options.findIndex(option => p.selected(option));
    setActive(text ? 0 : Math.max(at, 0));
    setOpen(true);
  };

  useLayer(open, () => close(true));
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) close(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    const last = options.length - 1;
    switch (event.key) {
      case "ArrowDown": event.preventDefault(); setActive(at => Math.min(at + 1, last)); break;
      case "ArrowUp": event.preventDefault(); setActive(at => Math.max(at - 1, 0)); break;
      case "Home": event.preventDefault(); setActive(0); break;
      case "End": event.preventDefault(); setActive(last); break;
      case "Enter": {
        event.preventDefault();
        const option = options[active];
        if (option !== undefined) choose(option);
        break;
      }
      case "Escape": event.preventDefault(); close(true); break;
      case "Tab": close(false); break;
    }
  };

  const sized = (name: string) => p.size ? `${name} ${p.size}` : name;

  return <div className="dcombo" ref={root}>
    <button ref={button} type="button" id={p.id} className={sized("dcombo-field")} aria-haspopup="listbox" aria-expanded={open} aria-label={p.label} disabled={p.locked}
      onClick={() => (open ? close(true) : show(""))}
      onKeyDown={event => {
        if (event.key === "ArrowDown" || event.key === "Enter" || event.key === " ") { event.preventDefault(); show(""); }
        else if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey) { event.preventDefault(); show(event.key); }
      }}>
      {p.field}<Icon name="caretDown" size={12} />
    </button>
    {open && <div className={sized("dcombo-panel")} ref={panel} style={place} data-keeps-escape="">
      <input type="text" role="combobox" autoFocus={!MOBILE} aria-label={p.searchLabel} aria-expanded="true" aria-controls={listId} aria-autocomplete="list"
        aria-activedescendant={options[active] !== undefined ? `${listId}-${active}` : undefined} placeholder={p.placeholder} autoComplete="off" spellCheck={false}
        value={query} onChange={event => { setQuery(event.currentTarget.value); setActive(0); }} onKeyDown={keys} />
      {p.toolbar}
      <div className="dcombo-list" role="listbox" id={listId} ref={list} aria-label={p.listLabel} aria-multiselectable={p.multiple || undefined}>
        {options.map((option, index) => {
          const heading = p.heading(options, index, query);
          const selected = p.selected(option), disabled = p.disabled?.(option) ?? false;
          return <div key={p.optionKey(option)} role="presentation">
            {heading && <div className="dcombo-group" role="presentation">{heading}</div>}
            <div id={`${listId}-${index}`} data-index={index} role="option" aria-selected={selected} aria-disabled={disabled || undefined} className={`dcombo-row${index === active ? " on" : ""}`}
              onPointerMove={() => { if (index !== active) setActive(index); }} onPointerDown={event => event.preventDefault()} onClick={() => { setActive(index); choose(option); }}>
              <span className="dcombo-check">{selected && <Icon name="check" size={12} />}</span>
              {p.row(option)}
            </div>
          </div>;
        })}
        {note}
      </div>
    </div>}
  </div>;
}

const EMPTY_RESULTS: ComboResults<never> = { options: [], note: null };

/// The gap kept between a panel and the window's edges.
const EDGE = 8;
/// Below this much room under the field, a panel opens above it when there is more there.
const ROOM_BELOW = 260;

function samePlacement(a: CSSProperties | undefined, b: CSSProperties): boolean {
  return a !== undefined
    && a.top === b.top
    && a.bottom === b.bottom
    && a.left === b.left
    && a.minWidth === b.minWidth
    && a.maxHeight === b.maxHeight;
}

/// Where an open panel sits: fixed to the window under its field (above it when there
/// is no room below), its right edge on the field's, moved in to stay inside the window,
/// so no scrolling pane around it clips it. Followed on scroll and resize.
function usePlacement(open: boolean, field: RefObject<HTMLButtonElement | null>, panel: RefObject<HTMLDivElement | null>): CSSProperties | undefined {
  const [place, setPlace] = useState<CSSProperties | undefined>(undefined);

  useLayoutEffect(() => {
    if (!open) return;
    const follow = () => {
      const rect = field.current?.getBoundingClientRect();
      if (!rect) return;
      // The panel's own width from the stylesheet, at least the field's.
      const width = Math.max(panel.current?.offsetWidth ?? 0, rect.width);
      const next = placement(rect, width, window.innerWidth, window.innerHeight);
      setPlace(prev => (samePlacement(prev, next) ? prev : next));
    };
    follow();
    window.addEventListener("resize", follow);
    window.addEventListener("scroll", follow, true);
    return () => {
      window.removeEventListener("resize", follow);
      window.removeEventListener("scroll", follow, true);
    };
  }, [open]);

  return open ? place : undefined;
}

/// Where a panel `wide` pixels across sits for a field at `rect`, in a window `width`
/// by `height`.
export function placement(rect: { top: number; bottom: number; right: number; width: number }, wide: number, width: number, height: number): CSSProperties {
  const panel = Math.min(wide, width - 2 * EDGE);
  const left = Math.min(Math.max(rect.right - panel, EDGE), width - panel - EDGE);
  const below = height - rect.bottom - EDGE;
  const above = rect.top - EDGE;
  const up = below < ROOM_BELOW && above > below;
  const room = Math.max((up ? above : below) - 4, 120);
  const vertical: CSSProperties = up ? { bottom: height - rect.top + 4 } : { top: rect.bottom + 4 };
  return { ...vertical, left, minWidth: rect.width, maxHeight: room };
}
