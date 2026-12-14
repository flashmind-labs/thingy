// Native OpenUI Lang renderer for the assistant's replies.
// A reply's markup is written as HTML, so each fenced `openui` block in it is
// found after the write and drawn by React in a host placed before the block,
// with the skin's tokens and no iframe.
import { memo, useMemo, useState, type CSSProperties, type FormEvent, type ReactNode } from "react";
import { createDocumentScope } from "./document-root.tsx";
import { CopyButton, Spinner } from "./kit.tsx";
import {
  formatOpenUiForm,
  parseOpenUi,
  type OpenUiBar,
  type OpenUiButtonNode,
  type OpenUiFieldNode,
  type OpenUiNode,
  type OpenUiTone,
} from "./openui-state.ts";

/// Sends a button's prompt or a form's values as the user's next message.
export type OpenUiActionHandler = (text: string) => void;

// ---------- Blocks in a reply ----------

/// The blocks drawn in one reply: their hosts, in the order of the blocks.
interface Drawn { id: number; hosts: HTMLElement[] }
const drawn = new WeakMap<HTMLElement, Drawn>();
const scope = createDocumentScope<string>();
let replies = 0;

/// What the next flush gives React: blocks to draw and slots to drop.
let pending: { slot: string; host: HTMLElement; content: ReactNode }[] = [], dropped: string[] = [], queued = false;

/// The flush runs after the caller returns, since a reply is written while React commits.
function flushSoon() {
  if (queued) return;
  queued = true;
  queueMicrotask(() => {
    queued = false;
    const draw = pending, drop = dropped;
    pending = [];
    dropped = [];
    if (drop.length) scope.remove(drop);
    if (draw.length) scope.set(draw);
  });
}

const OPENUI_BLOCKS = "pre > code.language-openui, pre > code.language-openui-streaming";

/// Draws the OpenUI blocks in `reply`, whose markup was just written. A block
/// keeps its host from one write to the next, so a reply that streams on does
/// not reset a form the reader is filling in. `onAction` is null where the
/// reader cannot answer.
export function drawOpenUi(reply: HTMLElement, onAction: OpenUiActionHandler | null) {
  const codes = reply.querySelectorAll<HTMLElement>(OPENUI_BLOCKS);
  let state = drawn.get(reply) ?? null;
  if (!codes.length && !state) return;

  if (!state) {
    state = { id: ++replies, hosts: [] };
    drawn.set(reply, state);
  }

  const { id, hosts } = state;

  codes.forEach((code, index) => {
    const pre = code.parentElement;
    if (!pre) return;
    const host = hosts[index] ?? document.createElement("div");
    hosts[index] = host;
    host.className = "oui-host";
    // The source stays in the page, out of sight, under what it draws.
    pre.hidden = true;
    pre.before(host);
    const streaming = code.classList.contains("language-openui-streaming");
    pending.push({ slot: `${id}:${index}`, host, content: <OpenUiBlock source={code.textContent ?? ""} streaming={streaming} onAction={onAction} /> });
  });

  for (let index = hosts.length - 1; index >= codes.length; index--) {
    hosts.pop();
    dropped.push(`${id}:${index}`);
  }

  flushSoon();
}

/// Forgets the blocks of a reply that left the page.
export function dropOpenUi(reply: HTMLElement) {
  const state = drawn.get(reply);
  if (!state) return;
  drawn.delete(reply);
  const gone = new Set(state.hosts.map((_, index) => `${state.id}:${index}`));
  pending = pending.filter(entry => !gone.has(entry.slot));
  dropped.push(...gone);
  flushSoon();
}

// ---------- One block ----------

function toneClass(tone: OpenUiTone): string {
  return tone === "neutral" ? "" : ` tone-${tone}`;
}

export const OpenUiBlock = memo(function OpenUiBlock({ source, streaming, onAction }: { source: string; streaming: boolean; onAction: OpenUiActionHandler | null }) {
  const parsed = useMemo(() => parseOpenUi(source), [source]);
  const [showSource, setShowSource] = useState(false);
  const canAct = !streaming && onAction !== null;

  // A finished block with nothing to draw shows as the code it is.
  if (!parsed.root && !streaming) {
    return <pre className="dcode"><code className="language-openui-source">{source}</code></pre>;
  }

  return (
    <div className="oui-block" data-openui={streaming ? "streaming" : "ready"}>
      <div className="oui-tools" data-active={showSource ? "true" : undefined}>
        <button type="button" className="dcopy" onClick={() => setShowSource(open => !open)}>{showSource ? "View UI" : "Source"}</button>
        <CopyButton text={source} className="dcopy" />
      </div>

      {showSource ? (
        <pre className="oui-source"><code>{source}</code></pre>
      ) : parsed.root ? (
        <div className="oui-body">
          <OpenUiNodeView
            node={parsed.root}
            canAct={canAct}
            actionHint={streaming ? "Wait for the reply to finish" : null}
            onTrigger={text => { if (canAct) onAction(text); }}
          />
        </div>
      ) : (
        <div className="oui-loading"><Spinner dot /> Drawing</div>
      )}
    </div>
  );
});

interface NodeProps {
  node: OpenUiNode;
  canAct: boolean;
  actionHint: string | null;
  onTrigger(text: string): void;
}

function OpenUiNodeView({ node, canAct, actionHint, onTrigger }: NodeProps) {
  switch (node.kind) {
    case "stack":
      return (
        <div className={`oui-stack dir-${node.direction} gap-${node.gap}`}>
          {node.children.map((child, idx) => (
            <OpenUiNodeView key={idx} node={child} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />
          ))}
        </div>
      );
    case "grid": {
      const style: CSSProperties | undefined = node.columns
        ? { gridTemplateColumns: `repeat(${node.columns}, minmax(0, 1fr))` }
        : undefined;
      return (
        <div className="oui-grid" style={style}>
          {node.children.map((child, idx) => (
            <OpenUiNodeView key={idx} node={child} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />
          ))}
        </div>
      );
    }
    case "card":
      return (
        <div className="oui-card">
          {node.children.map((child, idx) => (
            <OpenUiNodeView key={idx} node={child} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />
          ))}
        </div>
      );
    case "divider":
      return <hr className="oui-divider" />;
    case "heading":
      return (
        <div className="oui-heading">
          <b className="oui-heading-title">{node.title}</b>
          {node.subtitle && <span className="oui-heading-sub">{node.subtitle}</span>}
        </div>
      );
    case "text":
      return <p className={`oui-text${toneClass(node.tone)}`}>{node.text}</p>;
    case "badge":
      return <span className={`oui-badge${toneClass(node.tone)}`}>{node.text}</span>;
    case "callout":
      return (
        <div className={`oui-callout${toneClass(node.tone)}`}>
          {node.title && <b className="oui-callout-title">{node.title}</b>}
          <span>{node.text}</span>
        </div>
      );
    case "stat":
      return (
        <div className="oui-stat">
          <span className="oui-stat-label">{node.label}</span>
          <span className="oui-stat-value">{node.value}</span>
          {node.detail && <span className={`oui-stat-detail${toneClass(node.tone)}`}>{node.detail}</span>}
        </div>
      );
    case "list":
      return (
        <div className="oui-list">
          {node.items.map((item, idx) => (
            <OpenUiNodeView key={idx} node={item} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />
          ))}
        </div>
      );
    case "row":
      return (
        <div className="oui-row">
          <div className="oui-row-main">
            <span className="oui-row-title">{node.title}</span>
            {node.subtitle && <span className="oui-row-sub">{node.subtitle}</span>}
          </div>
          {node.badge && <span className={`oui-badge${toneClass(node.tone)}`}>{node.badge}</span>}
        </div>
      );
    case "kv":
      return (
        <div className="oui-kv">
          <span className="oui-kv-label">{node.label}</span>
          <span className={`oui-kv-val${toneClass(node.tone)}`}>{node.value}</span>
        </div>
      );
    case "table":
      return (
        <div className="oui-table-wrap">
          <table className="oui-table">
            {node.columns.length > 0 && (
              <thead>
                <tr>
                  {node.columns.map((col, idx) => <th key={idx}>{col}</th>)}
                </tr>
              </thead>
            )}
            <tbody>
              {node.rows.map((row, rIdx) => (
                <tr key={rIdx}>
                  {row.map((cell, cIdx) => <td key={cIdx}>{cell}</td>)}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case "barchart":
      return <OpenUiBarChart title={node.title} bars={node.bars} />;
    case "actions":
      return (
        <div className="oui-actions">
          {node.buttons.map((button, idx) => (
            <OpenUiButton key={idx} button={button} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />
          ))}
        </div>
      );
    case "button":
      return <OpenUiButton button={node} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />;
    case "form":
      return <OpenUiForm name={node.name} fields={node.fields} submitLabel={node.submitLabel} canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />;
    case "input":
    case "textarea":
    case "select":
    case "toggle":
      return <OpenUiForm name={node.name} fields={[node]} submitLabel="Send" canAct={canAct} actionHint={actionHint} onTrigger={onTrigger} />;
  }
}

const BUTTON_LOOK: Record<OpenUiButtonNode["variant"], string> = { primary: "dbtn pri", secondary: "dbtn", quiet: "dbtn quiet", danger: "dbtn warn" };

function OpenUiButton({ button, canAct, actionHint, onTrigger }: { button: OpenUiButtonNode; canAct: boolean; actionHint: string | null; onTrigger(text: string): void }) {
  const title = !canAct ? actionHint : button.prompt !== button.label ? button.prompt : null;
  return (
    <button type="button" className={`${BUTTON_LOOK[button.variant]} oui-btn`} disabled={!canAct} title={title ?? undefined} onClick={() => onTrigger(button.prompt)}>
      {button.label}
    </button>
  );
}

function OpenUiBarChart({ title, bars }: { title: string; bars: readonly OpenUiBar[] }) {
  const hasCompare = bars.some(bar => bar.previous !== null);
  const max = Math.max(1, ...bars.flatMap(bar => bar.previous !== null ? [Math.abs(bar.value), Math.abs(bar.previous)] : [Math.abs(bar.value)]));

  return (
    <div className="oui-chart">
      <div className="oui-chart-head">
        <span>{title}</span>
        {hasCompare && <span className="oui-chart-legend">before and after</span>}
      </div>
      <div className="oui-chart-bars">
        {bars.map((bar, idx) => {
          const currRatio = Math.max(0, Math.min(1, Math.abs(bar.value) / max));
          const prevRatio = bar.previous !== null ? Math.max(0, Math.min(1, Math.abs(bar.previous) / max)) : null;
          return (
            <div className="oui-bar-row" key={idx}>
              <span className="oui-bar-label" title={bar.label}>{bar.label}</span>
              <div className="oui-bar-track">
                {prevRatio !== null && <span className="oui-bar-prev" style={{ transform: `scaleX(${prevRatio})` }} />}
                <span className={`oui-bar-curr${toneClass(bar.tone)}`} style={{ transform: `scaleX(${currRatio})` }} />
              </div>
              <span className="oui-bar-num">
                {bar.previous !== null ? `${bar.previous} to ${bar.value}` : String(bar.value)}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function initialFormValues(fields: readonly OpenUiFieldNode[]): Record<string, string | boolean> {
  const values: Record<string, string | boolean> = {};
  for (const field of fields) {
    values[field.name] = field.defaultValue;
  }
  return values;
}

function OpenUiForm({
  name,
  fields,
  submitLabel,
  canAct,
  actionHint,
  onTrigger,
}: {
  name: string;
  fields: readonly OpenUiFieldNode[];
  submitLabel: string;
  canAct: boolean;
  actionHint: string | null;
  onTrigger(text: string): void;
}) {
  const [values, setValues] = useState<Record<string, string | boolean>>(() => initialFormValues(fields));

  // Fill in defaults for fields that arrive later while streaming without overwriting user edits.
  const currentValue = (field: OpenUiFieldNode): string | boolean =>
    Object.prototype.hasOwnProperty.call(values, field.name) ? values[field.name] : field.defaultValue;

  const setField = (key: string, next: string | boolean) => {
    setValues(prev => ({ ...prev, [key]: next }));
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!canAct) return;
    const payload: Record<string, string | boolean> = {};
    for (const field of fields) payload[field.name] = currentValue(field);
    onTrigger(formatOpenUiForm(name, payload));
  };

  return (
    <form className="oui-form" onSubmit={handleSubmit}>
      {fields.map((field, idx) => {
        const val = currentValue(field);
        switch (field.kind) {
          case "input":
            return (
              <label className="oui-field" key={`${field.name}:${idx}`}>
                <span className="oui-field-label">{field.label}</span>
                <input
                  className="oui-input"
                  type="text"
                  name={field.name}
                  value={typeof val === "string" ? val : ""}
                  placeholder={field.placeholder}
                  required={field.required}
                  disabled={!canAct}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={e => setField(field.name, e.currentTarget.value)}
                />
              </label>
            );
          case "textarea":
            return (
              <label className="oui-field" key={`${field.name}:${idx}`}>
                <span className="oui-field-label">{field.label}</span>
                <textarea
                  className="oui-textarea"
                  name={field.name}
                  rows={field.rows}
                  value={typeof val === "string" ? val : ""}
                  placeholder={field.placeholder}
                  required={field.required}
                  disabled={!canAct}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={e => setField(field.name, e.currentTarget.value)}
                />
              </label>
            );
          case "select":
            return (
              <label className="oui-field" key={`${field.name}:${idx}`}>
                <span className="oui-field-label">{field.label}</span>
                <select
                  className="oui-input oui-select"
                  name={field.name}
                  value={typeof val === "string" ? val : field.defaultValue}
                  disabled={!canAct}
                  onChange={e => setField(field.name, e.currentTarget.value)}
                >
                  {field.options.map(option => <option key={option} value={option}>{option}</option>)}
                </select>
              </label>
            );
          case "toggle": {
            const checked = typeof val === "boolean" ? val : field.defaultValue;
            return (
              <div className="oui-toggle-row" key={`${field.name}:${idx}`}>
                <div className="oui-toggle-text">
                  <span className="oui-toggle-label">{field.label}</span>
                  {field.description && <span className="oui-toggle-desc">{field.description}</span>}
                </div>
                <button type="button" className="dswitch" role="switch" aria-checked={checked} aria-label={field.label} disabled={!canAct} onClick={() => setField(field.name, !checked)} />
              </div>
            );
          }
        }
      })}
      <div className="oui-actions">
        <button type="submit" className="dbtn pri oui-btn" disabled={!canAct} title={!canAct && actionHint ? actionHint : undefined}>{submitLabel}</button>
      </div>
    </form>
  );
}
