import { JSDOM } from "jsdom";
import { test } from "node:test";
import assert from "node:assert/strict";

const dom = new JSDOM("<body><div id='root'></div></body>");
Object.assign(globalThis, { window: dom.window, document: dom.window.document });
const { createElement } = await import("react");
const { flushSync } = await import("react-dom");
const { createRoot } = await import("react-dom/client");
const { SkillEditor } = await import("../src/lists/skill-editor.tsx");

test("skill validation retains the draft, caret and scroll", () => {
  const host = document.getElementById("root");
  assert.ok(host);
  const root = createRoot(host);
  const skill = { id: "one", name: "Example", description: "When needed", body: "Original", html: "", enabled: true, uses: 0, last_used: null, updated_at: "", edited: false, can_undo: false, retired_at: null };
  let saves = 0;
  const render = (error: string) => flushSync(() => root.render(createElement(SkillEditor, { skill, error, hints: { items: [], link: null, avatar: null, live: null }, save: () => saves++, cancel: () => {} })));
  render("");
  const body = host.querySelector<HTMLTextAreaElement>("#kbody");
  assert.ok(body);
  body.value = "New draft";
  body.setSelectionRange(2, 4);
  const scroll = host.querySelector<HTMLElement>(".dscroll");
  assert.ok(scroll);
  scroll.scrollTop = 20;
  render("Give the skill a name.");
  assert.equal(host.querySelector("#kbody"), body);
  assert.equal(body.value, "New draft");
  assert.equal(document.activeElement, body);
  assert.equal(body.selectionStart, 2);
  assert.equal(scroll.scrollTop, 20);
  [...host.querySelectorAll("button")].find(button => button.textContent?.startsWith("Save"))?.click();
  assert.equal(saves, 1);
  root.unmount();
});

test("a retired skill says it is off for going unused, a paused one says paused", async () => {
  const { skillMeta } = await import("../src/lists/skills.ts");
  const skill = { id: "one", name: "Example", description: "When needed", body: "", html: "", enabled: false, uses: 0, last_used: null, updated_at: "", edited: false, can_undo: false, retired_at: "2026-11-01T10:00:00Z" };
  assert.equal(skillMeta(skill), "Off: unused for 30 days");
  assert.equal(skillMeta({ ...skill, retired_at: null }), "Paused");
});
