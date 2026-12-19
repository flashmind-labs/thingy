import { JSDOM } from "jsdom";
import test from "node:test";
import assert from "node:assert/strict";

const dom = new JSDOM("<!doctype html><body><input id=field><input id=combo role=combobox aria-expanded=true></body>");
Object.assign(globalThis, { window: dom.window, document: dom.window.document, Element: dom.window.Element });
const { LayerStack, layerTakes, pushLayer, layerOpen } = await import("../src/ui/escape.ts");

const press = (target: Element, init: KeyboardEventInit = {}) => {
  const event = new dom.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  return event;
};
const byId = (id: string) => {
  const el = document.getElementById(id);
  assert.ok(el);
  return el;
};

test("the newest layer is on top, and removing one keeps the others in order", () => {
  const stack = new LayerStack();
  const a = () => {}, b = () => {}, c = () => {};
  stack.push(a);
  const leaveB = stack.push(b);
  stack.push(c);
  assert.equal(stack.top(), c);
  leaveB();
  leaveB();
  assert.equal(stack.size, 2);
  assert.equal(stack.top(), c);
});

test("Escape in a composition or an open combo box is not the layer's", () => {
  const field = byId("field"), combo = byId("combo");
  assert.equal(layerTakes({ key: "Escape", isComposing: false, target: field }), true);
  assert.equal(layerTakes({ key: "Escape", isComposing: true, target: field }), false);
  assert.equal(layerTakes({ key: "Escape", isComposing: false, target: combo }), false);
  assert.equal(layerTakes({ key: "Enter", isComposing: false, target: field }), false);
});

test("Escape anywhere closes only the top layer, and passes once none is open", () => {
  const closed: string[] = [];
  let behind = 0;
  const page = () => { behind++; };
  document.addEventListener("keydown", page);
  let leaveReader = () => {};
  const leaveSheet = pushLayer(() => { closed.push("sheet"); leaveSheet(); });
  leaveReader = pushLayer(() => { closed.push("reader"); leaveReader(); });

  // Focus on the body, as after a click in content with nothing focusable.
  const first = press(document.body);
  assert.deepEqual(closed, ["reader"]);
  assert.equal(first.defaultPrevented, true);
  assert.equal(behind, 0, "the page behind does not see it");

  press(byId("field"));
  assert.deepEqual(closed, ["reader", "sheet"]);
  assert.equal(layerOpen(), false);

  press(document.body);
  assert.equal(behind, 1, "with no layer open the page handles it");
  document.removeEventListener("keydown", page);
});
