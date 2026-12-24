// Escape goes back one step, the same in every window: it closes the topmost
// layer (a reader, a sheet, a menu), and only when none is open does the
// window's own handler go back a page or hide the window.
//
// Layers register here while open. One capturing listener on the document
// hands Escape to the newest layer wherever focus is, so a click on content
// with nothing focusable (an email's body) does not send Escape past it.

/// What a layer does with Escape. It sees the event, already stopped.
export type EscapeHandler = (event: KeyboardEvent) => void;

/// Open layers, the newest last.
export class LayerStack {
  private layers: { handler: EscapeHandler }[] = [];

  /// Adds a layer on top; the returned function removes it, once.
  push(handler: EscapeHandler): () => void {
    const layer = { handler };
    this.layers.push(layer);
    return () => {
      const index = this.layers.indexOf(layer);
      if (index !== -1) this.layers.splice(index, 1);
    };
  }

  top(): EscapeHandler | null {
    return this.layers.at(-1)?.handler ?? null;
  }

  get size() {
    return this.layers.length;
  }
}

/// A focused control that closes its own popup on Escape first: a combo
/// box or button with an open list, or one marked to keep Escape.
const OWNS_ESCAPE = "[data-keeps-escape], [aria-haspopup][aria-expanded=true], [role=combobox][aria-expanded=true]";

/// Whether this Escape belongs to the newest layer: not an IME composition
/// and not a control's open popup.
export function layerTakes(event: Pick<KeyboardEvent, "key" | "isComposing" | "target">): boolean {
  if (event.key !== "Escape" || event.isComposing) return false;
  return !(event.target instanceof Element && event.target.closest(OWNS_ESCAPE));
}

const stack = new LayerStack();
const changeListeners = new Set<() => void>();
const notifyChange = () => { for (const cb of changeListeners) cb(); };

/// Opens a layer that Escape closes before anything under it; call the
/// returned function when it closes.
export function pushLayer(handler: EscapeHandler): () => void {
  const remove = stack.push(handler);
  notifyChange();
  return () => {
    remove();
    notifyChange();
  };
}

export const layerOpen = () => stack.size > 0;

/// Invokes the topmost layer as if Escape was pressed; false when no layer is open.
export function popTopLayer(): boolean {
  const top = stack.top();
  if (!top) return false;
  top(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
  return true;
}

/// Subscribes to layer stack pushes and pops.
export function onLayerChange(cb: () => void): () => void {
  changeListeners.add(cb);
  return () => { changeListeners.delete(cb); };
}

if (typeof document !== "undefined") {
  document.addEventListener("keydown", event => {
    const top = stack.top();
    if (!top || !layerTakes(event)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    top(event);
  }, true);
}
