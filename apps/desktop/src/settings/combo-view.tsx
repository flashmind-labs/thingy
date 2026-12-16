import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Icon } from "../ui/icons.tsx";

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
  const { options, note } = p.search(query);

  const close = (refocus: boolean) => {
    setOpen(false);
    setQuery("");
    if (refocus) button.current?.focus();
  };
  const choose = (option: T) => {
    if (p.pick(option) === "close") close(true);
  };
  const show = (text: string) => {
    setQuery(text);
    const at = p.search(text).options.findIndex(option => p.selected(option));
    setActive(text ? 0 : Math.max(at, 0));
    setOpen(true);
  };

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
    {open && <div className={sized("dcombo-panel")} data-keeps-escape="">
      <input type="text" role="combobox" autoFocus aria-label={p.searchLabel} aria-expanded="true" aria-controls={listId} aria-autocomplete="list"
        aria-activedescendant={options[active] !== undefined ? `${listId}-${active}` : undefined} placeholder={p.placeholder} autoComplete="off" spellCheck={false}
        value={query} onChange={event => { setQuery(event.currentTarget.value); setActive(0); }} onKeyDown={keys} />
      <div className="dcombo-list" role="listbox" id={listId} ref={list} aria-label={p.listLabel} aria-multiselectable={p.multiple || undefined}>
        {options.map((option, index) => {
          const heading = p.heading(options, index, query);
          const selected = p.selected(option);
          return <div key={p.optionKey(option)} role="presentation">
            {heading && <div className="dcombo-group" role="presentation">{heading}</div>}
            <div id={`${listId}-${index}`} data-index={index} role="option" aria-selected={selected} className={`dcombo-row${index === active ? " on" : ""}`}
              onPointerMove={() => setActive(index)} onPointerDown={event => event.preventDefault()} onClick={() => { setActive(index); choose(option); }}>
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
