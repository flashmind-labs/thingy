// Thingy's OpenUI component library, for the official OpenUI Lang runtime.
// The runtime parses a block, keeps its `$state` and runs its actions; these
// components draw it with the skin's tokens. The assistant's instructions for
// writing a block are generated from this library, so the two cannot drift:
// `npm run openui-prompt` writes them where the server includes them.
import { createContext, useContext, useEffect, useRef, useState, type CSSProperties, type FormEvent, type ReactNode } from "react";
import { action, createLibrary, defineComponent, reactive, tagSchemaId, useFormName, useIsStreaming, useStateField, useTriggerAction, FormNameContext } from "@openuidev/react-lang";
import { z } from "zod/v4";

export { Renderer } from "@openuidev/react-lang";

// ---------- Shared argument types ----------

const TONES = ["ok", "warn", "err", "accent", "muted"] as const;
const Tone = z.enum(TONES);
tagSchemaId(Tone, "Tone");

const toneClass = (tone: z.infer<typeof Tone> | undefined): string => tone ? ` tone-${tone}` : "";

/// A value the assistant may write as text or as a number.
const Scalar = z.union([z.string(), z.number()]);

const WAIT_HINT = "Wait for the reply to finish";

// ---------- Layout ----------

const Stack = defineComponent({
  name: "Stack",
  description: "Layout, a column unless direction is \"row\"",
  props: z.object({ children: z.array(z.any()), direction: z.enum(["column", "row"]).optional(), gap: z.enum(["s", "m", "l"]).optional() }),
  component: ({ props, renderNode }) => (
    <div className={`oui-stack dir-${props.direction ?? "column"} gap-${props.gap ?? "m"}`}>{renderNode(props.children)}</div>
  ),
});

const Grid = defineComponent({
  name: "Grid",
  description: "Side by side, 1 to 4 columns",
  props: z.object({ children: z.array(z.any()), columns: z.number().optional() }),
  component: ({ props, renderNode }) => {
    const columns = props.columns && props.columns >= 1 && props.columns <= 4 ? Math.round(props.columns) : null;
    const style: CSSProperties | undefined = columns ? { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` } : undefined;
    return <div className="oui-grid" style={style}>{renderNode(props.children)}</div>;
  },
});

const Card = defineComponent({
  name: "Card",
  description: "A group that belongs together",
  props: z.object({ children: z.array(z.any()) }),
  component: ({ props, renderNode }) => <div className="oui-card">{renderNode(props.children)}</div>,
});

const Divider = defineComponent({
  name: "Divider",
  description: "",
  props: z.object({}),
  component: () => <hr className="oui-divider" />,
});

const Tab = defineComponent({
  name: "Tab",
  description: "",
  props: z.object({ label: z.string(), children: z.array(z.any()) }),
  component: ({ props, renderNode }) => <div className="oui-stack dir-column gap-m">{renderNode(props.children)}</div>,
});

const Tabs = defineComponent({
  name: "Tabs",
  description: "Views to switch between",
  props: z.object({ tabs: z.array(Tab.ref) }),
  component: ({ props, renderNode }) => {
    const [picked, setPicked] = useState(0);
    const open = Math.min(picked, Math.max(0, props.tabs.length - 1));

    return (
      <div className="oui-tabs">
        <div className="oui-tablist" role="tablist">
          {props.tabs.map((tab, index) => (
            <button type="button" key={index} role="tab" className="oui-tab" aria-selected={index === open} onClick={() => setPicked(index)}>{tab.props.label}</button>
          ))}
        </div>
        <div role="tabpanel">{renderNode(props.tabs[open])}</div>
      </div>
    );
  },
});

// ---------- Content ----------

const Heading = defineComponent({
  name: "Heading",
  description: "",
  props: z.object({ title: z.string(), subtitle: z.string().optional() }),
  component: ({ props }) => (
    <div className="oui-heading">
      <b className="oui-heading-title">{props.title}</b>
      {props.subtitle && <span className="oui-heading-sub">{props.subtitle}</span>}
    </div>
  ),
});

const Text = defineComponent({
  name: "Text",
  description: "",
  props: z.object({ text: Scalar, tone: Tone.optional() }),
  component: ({ props }) => <p className={`oui-text${toneClass(props.tone)}`}>{props.text}</p>,
});

const Badge = defineComponent({
  name: "Badge",
  description: "",
  props: z.object({ text: Scalar, tone: Tone.optional() }),
  component: ({ props }) => <span className={`oui-badge${toneClass(props.tone)}`}>{props.text}</span>,
});

const Callout = defineComponent({
  name: "Callout",
  description: "A notice",
  props: z.object({ tone: Tone, text: z.string(), title: z.string().optional() }),
  component: ({ props }) => (
    <div className={`oui-callout${toneClass(props.tone)}`}>
      {props.title && <b className="oui-callout-title">{props.title}</b>}
      <span>{props.text}</span>
    </div>
  ),
});

const Stat = defineComponent({
  name: "Stat",
  description: "One number; put several in a Grid",
  props: z.object({ label: z.string(), value: Scalar, detail: z.string().optional(), tone: Tone.optional() }),
  component: ({ props }) => (
    <div className="oui-stat">
      <span className="oui-stat-label">{props.label}</span>
      <span className="oui-stat-value">{props.value}</span>
      {props.detail && <span className={`oui-stat-detail${toneClass(props.tone)}`}>{props.detail}</span>}
    </div>
  ),
});

const Row = defineComponent({
  name: "Row",
  description: "An item with a short badge",
  props: z.object({ title: z.string(), subtitle: z.string().optional(), badge: Scalar.optional(), tone: Tone.optional() }),
  component: ({ props }) => (
    <div className="oui-row">
      <div className="oui-row-main">
        <span className="oui-row-title">{props.title}</span>
        {props.subtitle && <span className="oui-row-sub">{props.subtitle}</span>}
      </div>
      {props.badge !== undefined && props.badge !== "" && <span className={`oui-badge${toneClass(props.tone)}`}>{props.badge}</span>}
    </div>
  ),
});

const KV = defineComponent({
  name: "KV",
  description: "A detail line",
  props: z.object({ label: z.string(), value: Scalar, tone: Tone.optional() }),
  component: ({ props }) => (
    <div className="oui-kv">
      <span className="oui-kv-label">{props.label}</span>
      <span className={`oui-kv-val${toneClass(props.tone)}`}>{props.value}</span>
    </div>
  ),
});

const List = defineComponent({
  name: "List",
  description: "",
  props: z.object({ rows: z.array(z.union([Row.ref, KV.ref])) }),
  component: ({ props, renderNode }) => <div className="oui-list">{renderNode(props.rows)}</div>,
});

const Table = defineComponent({
  name: "Table",
  description: "",
  props: z.object({ columns: z.array(z.string()), rows: z.array(z.array(z.union([z.string(), z.number(), Badge.ref]))) }),
  component: ({ props, renderNode }) => (
    <div className="oui-table-wrap">
      <table className="oui-table">
        {props.columns.length > 0 && (
          <thead>
            <tr>{props.columns.map((column, index) => <th key={index}>{column}</th>)}</tr>
          </thead>
        )}
        <tbody>
          {props.rows.map((row, rowIndex) => (
            <tr key={rowIndex}>{row.map((cell, cellIndex) => <td key={cellIndex}>{renderNode(cell)}</td>)}</tr>
          ))}
        </tbody>
      </table>
    </div>
  ),
});

const Bar = defineComponent({
  name: "Bar",
  description: "Bar(label, value, tone), or Bar(label, before, after, tone) to compare",
  props: z.object({ label: z.string(), value: z.number(), after: z.union([z.number(), Tone]).optional(), tone: Tone.optional() }),
  component: () => null,
});

const BarChart = defineComponent({
  name: "BarChart",
  description: "",
  props: z.object({ title: z.string(), bars: z.array(Bar.ref) }),
  component: ({ props }) => {
    // A bar's third argument is its tone, or the newer of two numbers.
    const bars = props.bars.map(({ props: bar }) => typeof bar.after === "number"
      ? { label: bar.label, previous: bar.value, value: bar.after, tone: bar.tone }
      : { label: bar.label, previous: null, value: bar.value, tone: bar.after ?? bar.tone });
    const compares = bars.some(bar => bar.previous !== null);
    const max = Math.max(1, ...bars.flatMap(bar => [Math.abs(bar.value), Math.abs(bar.previous ?? 0)]));
    const share = (value: number) => Math.max(0, Math.min(1, Math.abs(value) / max));

    return (
      <div className="oui-chart">
        <div className="oui-chart-head">
          <span>{props.title}</span>
          {compares && <span className="oui-chart-legend">before and after</span>}
        </div>
        <div className="oui-chart-bars">
          {bars.map((bar, index) => (
            <div className="oui-bar-row" key={index}>
              <span className="oui-bar-label" title={bar.label}>{bar.label}</span>
              <div className="oui-bar-track">
                {bar.previous !== null && <span className="oui-bar-prev" style={{ transform: `scaleX(${share(bar.previous)})` }} />}
                <span className={`oui-bar-curr${toneClass(bar.tone)}`} style={{ transform: `scaleX(${share(bar.value)})` }} />
              </div>
              <span className="oui-bar-num">{bar.previous !== null ? `${bar.previous} to ${bar.value}` : String(bar.value)}</span>
            </div>
          ))}
        </div>
      </div>
    );
  },
});

// ---------- Actions ----------

const BUTTON_LOOK = { primary: "dbtn pri", secondary: "dbtn", quiet: "dbtn quiet", danger: "dbtn warn" } as const;

const Button = defineComponent({
  name: "Button",
  description: "\"primary\" for the one you recommend",
  props: z.object({ label: z.string(), action: action().optional(), variant: z.enum(["primary", "secondary", "quiet", "danger"]).optional() }),
  component: ({ props }) => {
    const trigger = useTriggerAction(), form = useFormName(), streaming = useIsStreaming();
    // The parser lets a plain string through where an action belongs: it is the message to send.
    const written: unknown = props.action;
    const click = () => void (typeof written === "string" ? trigger(written, form) : trigger(props.label, form, props.action));

    return (
      <button type="button" className={`${BUTTON_LOOK[props.variant ?? "secondary"]} oui-btn`} disabled={streaming} title={streaming ? WAIT_HINT : undefined} onClick={click}>
        {props.label}
      </button>
    );
  },
});

const Link = defineComponent({
  name: "Link",
  description: "Opens a web page",
  props: z.object({ label: z.string(), url: z.string() }),
  component: ({ props }) => {
    const trigger = useTriggerAction();
    // The page opens the way a button's `@OpenUrl` does, never inside the app's own window.
    return <button type="button" className="oui-link" title={props.url} onClick={() => void trigger(props.label, undefined, { type: "open_url", params: { url: props.url } })}>{props.label}</button>;
  },
});

const Actions = defineComponent({
  name: "Actions",
  description: "A row of buttons",
  props: z.object({ buttons: z.array(z.union([Button.ref, Link.ref])) }),
  component: ({ props, renderNode }) => <div className="oui-actions">{renderNode(props.buttons)}</div>,
});

// ---------- Forms ----------

type FieldValue = string | boolean;
/// The fields of the form around a field, by name, each with a reader of what it holds now.
const FormFieldsContext = createContext<Map<string, () => FieldValue> | null>(null);

const asText = (value: unknown): string | null => typeof value === "string" ? value : typeof value === "number" ? String(value) : null;
const asFlag = (value: unknown): boolean | null => typeof value === "boolean" ? value : null;

/// A field's value and its setter. The value lives in the `$variable` the
/// block binds it to, or else in the runtime's form state, so it survives the
/// reply streaming on. A form around the field reads it when it sends.
function useField<T extends FieldValue>(name: string, binding: unknown, narrow: (value: unknown) => T | null, fallback: T): [T, (next: T) => void] {
  const field = useStateField(name, binding), fields = useContext(FormFieldsContext);
  const value = narrow(field.value) ?? fallback, latest = useRef<FieldValue>(value);
  latest.current = value;

  useEffect(() => {
    if (!fields) return;
    fields.set(name, () => latest.current);
    return () => { fields.delete(name); };
  }, [fields, name]);

  return [value, field.setValue];
}

const Form = defineComponent({
  name: "Form",
  description: "Its button sends the fields to you",
  props: z.object({ name: z.string(), fields: z.array(z.any()), submitLabel: z.string().optional() }),
  component: ({ props, renderNode }) => {
    const trigger = useTriggerAction(), streaming = useIsStreaming();
    const [fields] = useState(() => new Map<string, () => FieldValue>());

    const submit = (event: FormEvent) => {
      event.preventDefault();
      if (streaming) return;
      const lines = [...fields].map(([field, read]) => {
        const value = read();
        return `- ${field}: ${typeof value === "boolean" ? (value ? "yes" : "no") : value}`;
      });
      void trigger(lines.length ? `Form ${props.name}:\n${lines.join("\n")}` : `Submitted form ${props.name}.`, props.name);
    };

    return (
      <FormNameContext.Provider value={props.name}>
        <FormFieldsContext.Provider value={fields}>
          <form className="oui-form" onSubmit={submit}>
            {renderNode(props.fields)}
            <div className="oui-actions">
              <button type="submit" className="dbtn pri oui-btn" disabled={streaming} title={streaming ? WAIT_HINT : undefined}>{props.submitLabel ?? "Send"}</button>
            </div>
          </form>
        </FormFieldsContext.Provider>
      </FormNameContext.Provider>
    );
  },
});

function FieldLabel({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="oui-field">
      <span className="oui-field-label">{label}</span>
      {children}
    </label>
  );
}

const Input = defineComponent({
  name: "Input",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), value: reactive(z.string().optional()), placeholder: z.string().optional(), required: z.boolean().optional() }),
  component: ({ props }) => {
    const [value, setValue] = useField(props.name, props.value, asText, ""), streaming = useIsStreaming();
    return (
      <FieldLabel label={props.label}>
        <input className="oui-input" type="text" name={props.name} value={value} placeholder={props.placeholder} required={props.required} disabled={streaming} autoComplete="off" spellCheck={false} onChange={event => setValue(event.currentTarget.value)} />
      </FieldLabel>
    );
  },
});

const TextArea = defineComponent({
  name: "TextArea",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), value: reactive(z.string().optional()), placeholder: z.string().optional(), rows: z.number().optional() }),
  component: ({ props }) => {
    const [value, setValue] = useField(props.name, props.value, asText, ""), streaming = useIsStreaming();
    const rows = props.rows && props.rows >= 2 && props.rows <= 10 ? Math.round(props.rows) : 3;
    return (
      <FieldLabel label={props.label}>
        <textarea className="oui-textarea" name={props.name} rows={rows} value={value} placeholder={props.placeholder} disabled={streaming} autoComplete="off" spellCheck={false} onChange={event => setValue(event.currentTarget.value)} />
      </FieldLabel>
    );
  },
});

const Select = defineComponent({
  name: "Select",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), options: z.array(z.string()), value: reactive(z.string().optional()) }),
  component: ({ props }) => {
    const [held, setValue] = useField(props.name, props.value, value => { const text = asText(value); return text !== null && props.options.includes(text) ? text : null; }, props.options[0] ?? "");
    const streaming = useIsStreaming();
    return (
      <FieldLabel label={props.label}>
        <select className="oui-input oui-select" name={props.name} value={held} disabled={streaming} onChange={event => setValue(event.currentTarget.value)}>
          {props.options.map(option => <option key={option} value={option}>{option}</option>)}
        </select>
      </FieldLabel>
    );
  },
});

const Toggle = defineComponent({
  name: "Toggle",
  description: "",
  props: z.object({ name: z.string(), label: z.string(), description: z.string().optional(), on: reactive(z.boolean().optional()) }),
  component: ({ props }) => {
    const [on, setOn] = useField(props.name, props.on, asFlag, false), streaming = useIsStreaming();
    return (
      <div className="oui-toggle-row">
        <div className="oui-toggle-text">
          <span className="oui-toggle-label">{props.label}</span>
          {props.description && <span className="oui-toggle-desc">{props.description}</span>}
        </div>
        <button type="button" className="dswitch" role="switch" aria-checked={on} aria-label={props.label} disabled={streaming} onClick={() => setOn(!on)} />
      </div>
    );
  },
});

// ---------- The library and its prompt ----------

export const thingyLibrary = createLibrary({
  id: "thingy",
  root: "Stack",
  components: [Stack, Grid, Card, Divider, Tabs, Tab, Heading, Text, Badge, Callout, Stat, List, Row, KV, Table, BarChart, Bar, Actions, Button, Link, Form, Input, TextArea, Select, Toggle],
});
