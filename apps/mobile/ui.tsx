import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ChevronLeft, ChevronRight, ChevronsUpDown } from "lucide-react";
import { useBackHandler } from "./back";

/// A screen over the chat: its header, what it lists, and the one button that
/// finishes it.
export function Page({
  title,
  back,
  busy = false,
  action = null,
  footer = null,
  className = "",
  children,
}: {
  title: string;
  back: () => void;
  busy?: boolean;
  action?: ReactNode;
  footer?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  useBackHandler(true, () => {
    if (!busy) back();
  });
  return (
    <>
      <header className="page-head">
        <button aria-label="Back" disabled={busy} onClick={back}>
          <ChevronLeft size={24} />
        </button>
        <h1>{title}</h1>
        {action}
      </header>
      <section className={"page " + className}>{children}</section>
      {footer && <footer className="page-foot">{footer}</footer>}
    </>
  );
}

/// Rows that belong together, under their name and over a note.
export function Group({
  label = "",
  note = "",
  children,
}: {
  label?: string;
  note?: string;
  children: ReactNode;
}) {
  return (
    <div className="group">
      {label && <h2>{label}</h2>}
      <div className="rows">{children}</div>
      {note && <p className="group-note">{note}</p>}
    </div>
  );
}

function RowText({ title, detail }: { title: string; detail: ReactNode }) {
  return (
    <span className="row-text">
      <b>{title}</b>
      {detail && <small>{detail}</small>}
    </span>
  );
}

/// One thing in a group. With `open` the row is a button that leads on;
/// `end` is a control of its own beside it.
export function Row({
  title,
  detail = "",
  value = "",
  icon = null,
  end = null,
  open = null,
  leads = true,
  danger = false,
  busy = false,
}: {
  title: string;
  detail?: ReactNode;
  value?: string;
  icon?: ReactNode;
  end?: ReactNode;
  open?: (() => void) | null;
  /** Whether the row opens a screen, which its arrow says. */
  leads?: boolean;
  danger?: boolean;
  busy?: boolean;
}) {
  const body = (
    <>
      {icon && <span className="row-icon">{icon}</span>}
      <RowText title={title} detail={detail} />
      {value && <span className="row-value">{value}</span>}
      {open && leads && !end && (
        <ChevronRight className="row-arrow" size={18} />
      )}
    </>
  );
  return (
    <div className={danger ? "row danger" : "row"}>
      {open ? (
        <button
          type="button"
          className="row-main"
          disabled={busy}
          onClick={open}
        >
          {body}
        </button>
      ) : (
        <div className="row-main">{body}</div>
      )}
      {end}
    </div>
  );
}

export function Switch({
  label,
  on,
  busy = false,
  change,
}: {
  label: string;
  on: boolean;
  busy?: boolean;
  change: () => void;
}) {
  return (
    <button
      type="button"
      className="switch"
      role="switch"
      aria-label={label}
      aria-checked={on}
      disabled={busy}
      onClick={change}
    >
      <span />
    </button>
  );
}

/// A row that picks one of a few values with the phone's own list.
export function Pick({
  label,
  detail = "",
  value,
  options,
  busy = false,
  change,
}: {
  label: string;
  detail?: string;
  value: string;
  options: readonly (readonly [value: string, label: string])[];
  busy?: boolean;
  change: (value: string) => void;
}) {
  // A value the list does not have still shows as itself.
  const shown = options.some(([v]) => v === value)
    ? options
    : [...options, [value, value] as const];
  return (
    <label className="row pick">
      <span className="row-main">
        <RowText title={label} detail={detail} />
        <span className="row-value">
          {shown.find(([v]) => v === value)?.[1]}
        </span>
        <ChevronsUpDown className="row-arrow" size={16} />
      </span>
      <select
        aria-label={label}
        value={value}
        disabled={busy}
        onChange={(e) => change(e.target.value)}
      >
        {shown.map(([v, name]) => (
          <option key={v} value={v}>
            {name}
          </option>
        ))}
      </select>
    </label>
  );
}

export function Check({
  label,
  icon = null,
  on,
  change,
}: {
  label: string;
  icon?: ReactNode;
  on: boolean;
  change: (on: boolean) => void;
}) {
  return (
    <label className="row">
      <span className="row-main">
        {icon && <span className="row-icon">{icon}</span>}
        <RowText title={label} detail="" />
        <input
          type="checkbox"
          checked={on}
          onChange={(e) => change(e.target.checked)}
        />
      </span>
    </label>
  );
}

export function Field({
  label,
  hint = "",
  children,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <label className="field">
      <span>{label}</span>
      {children}
      {hint && <small>{hint}</small>}
    </label>
  );
}

/// What a screen shows before it has anything to list.
export function Empty({
  title,
  icon = null,
  children = null,
}: {
  title: string;
  icon?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="page-empty">
      {icon}
      <h2>{title}</h2>
      {children}
    </div>
  );
}

/// A sheet from the bottom of the screen. A tap beside it closes it.
export function Sheet({
  label,
  title = label,
  busy = false,
  close,
  children,
}: {
  label: string;
  title?: string;
  busy?: boolean;
  close: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useBackHandler(true, () => {
    if (!busy) close();
  });
  useEffect(() => {
    ref.current?.showModal();
    // The sheet takes the focus, so no button looks picked.
    ref.current?.focus();
  }, []);
  return createPortal(
    <dialog
      className="sheet"
      aria-label={label}
      ref={ref}
      tabIndex={-1}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) close();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) close();
      }}
    >
      <div>
        {title && <h2>{title}</h2>}
        {children}
      </div>
    </dialog>,
    document.body,
  );
}

/// A row whose tap asks first, in a sheet.
export function Confirm({
  label,
  detail = "",
  text = "",
  icon = null,
  danger = false,
  busy = false,
  confirm,
}: {
  label: string;
  detail?: string;
  /** What the sheet says will happen. */
  text?: string;
  icon?: ReactNode;
  danger?: boolean;
  busy?: boolean;
  confirm: () => void;
}) {
  const [asked, ask] = useState(false);
  return (
    <>
      <Row
        title={label}
        detail={detail}
        icon={icon}
        danger={danger}
        busy={busy}
        leads={false}
        open={() => ask(true)}
      />
      {asked && (
        <Sheet label={label} title={label + "?"} close={() => ask(false)}>
          {text && <p>{text}</p>}
          <div className="acts">
            <button className="dbtn" onClick={() => ask(false)}>
              Cancel
            </button>
            <button
              className={danger ? "dbtn stop" : "dbtn pri"}
              onClick={() => {
                ask(false);
                confirm();
              }}
            >
              Confirm
            </button>
          </div>
        </Sheet>
      )}
    </>
  );
}
