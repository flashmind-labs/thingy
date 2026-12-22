import { bar } from "./chat-dom-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { enqueue, popQueued } from "../src/chat/queue.ts";
import { textPrompt } from "../src/chat/queue-state.ts";
import { attached } from "../src/chat/attach.ts";
import { renderChat } from "../src/chat/chat.ts";
import { queued, S } from "../src/bar/core.ts";

globalThis.getComputedStyle = window.getComputedStyle.bind(window);

const SESSION = "00000000-0000-4000-8000-000000000002";

test("Up takes the last queued prompt back to edit, one at a time", () => {
  S.link = "linked";
  S.view = "chat";
  S.session = SESSION;
  renderChat();
  const ask = bar.querySelector("#ask") as unknown as HTMLTextAreaElement;
  enqueue(textPrompt("first"));
  enqueue(textPrompt("second"));
  // A stopped reply holds the queue.
  queued.get(SESSION)!.held = true;

  assert.equal(popQueued(), true);
  assert.equal(ask.value, "second");
  assert.deepEqual(queued.get(SESSION)?.list, [textPrompt("first")]);
  assert.match(bar.querySelector(".dhints")!.textContent!, /edit queued/);

  ask.value = "";
  assert.equal(popQueued(), true);
  assert.equal(ask.value, "first");
  assert.equal(queued.has(SESSION), false);
  assert.equal(bar.querySelector("#queue"), null);
  assert.doesNotMatch(bar.querySelector(".dhints")!.textContent!, /edit queued/);
  assert.equal(popQueued(), false);
});

test("a queued prompt goes back in the field with its pictures, unless they do not fit with the ones there", () => {
  const ask = bar.querySelector("#ask") as unknown as HTMLTextAreaElement;
  ask.value = "";
  const prompt = { text: "look", pics: ["data:a"], files: [] };
  enqueue(prompt);
  assert.equal(bar.querySelector("#queue .qpic")?.getAttribute("src"), "data:a");

  attached.pics = Array.from({ length: 8 }, (_, i) => `data:${i}`);
  assert.equal(popQueued(), true);
  assert.deepEqual(queued.get(SESSION)?.list, [prompt], "it stays queued");
  assert.equal(attached.pics.length, 8);

  attached.pics = ["data:b"];
  assert.equal(popQueued(), true);
  assert.equal(ask.value, "look");
  assert.deepEqual(attached.pics, ["data:a", "data:b"]);
  assert.equal(queued.has(SESSION), false);
  attached.pics = [];
  clearTimeout(attached.timer);
});
