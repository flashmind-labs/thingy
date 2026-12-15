import test from "node:test";
import assert from "node:assert/strict";
import { earconForToast, earconForView, mayPlay } from "../src/avatar/earcons.ts";
import type { PanelView } from "../src/avatar/pill-state.ts";

const view = (over: Partial<PanelView>): PanelView => ({
  phase: "listening", words: "", partial: "", steady: "", ready: true, line: null, step: null, step_app: null, reply: "", rows: [], progress: null, sounds: true,
  speaking: false, hold_only: false, finishing: false, title: null, ...over,
});

test("live mode sounds ready once its microphone sends sound, and done when a reply ends", () => {
  assert.equal(earconForView(null, view({ ready: false })), null);
  assert.equal(earconForView(view({ ready: false }), view({ ready: false })), null);
  assert.equal(earconForView(view({ ready: false }), view({})), "ready");
  assert.equal(earconForView(null, view({})), "ready");
  assert.equal(earconForView(view({}), view({})), null);
  assert.equal(earconForView(null, view({ phase: "speaking", title: "A note" })), null);
  assert.equal(earconForView(view({ phase: "speaking" }), view({ line: "Done." })), "done");
  assert.equal(earconForView(view({ phase: "thinking" }), view({})), null);
  assert.equal(earconForView(view({}), view({ line: "Done." })), null);
});

test("a failure sounds low, and a stop falls", () => {
  assert.equal(earconForToast("Out of model credits.", true), "error");
  assert.equal(earconForToast("Stopped", false), "off");
  assert.equal(earconForToast("Cancelled", false), "off");
  assert.equal(earconForToast("Nothing to repeat", false), null);
});

test("no sound plays while the user talks, or with sounds off", () => {
  assert.equal(mayPlay(null), true);
  assert.equal(mayPlay(view({})), true);
  assert.equal(mayPlay(view({ partial: "open" })), false);
  assert.equal(mayPlay(view({ words: "open my" })), false);
  assert.equal(mayPlay(view({ phase: "holding" })), false);
  assert.equal(mayPlay(view({ sounds: false })), false);
});
