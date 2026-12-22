import { test } from "node:test";
import assert from "node:assert/strict";
import { PageTiming, pageName } from "../src/center/page-timing.ts";

test("only the visible, current navigation is recorded after two frames", () => {
  let now = 0, visible = true;
  const frames: (() => void)[] = [], samples: [string, number][] = [];
  const timer = new PageTiming(() => now, cb => frames.push(cb), () => visible, (page, ms) => samples.push([page, ms]));
  timer.start("home")();
  frames.shift()!();
  now = 20;
  timer.start("agent")();
  frames.shift()!(); // Home's second frame is superseded.
  frames.shift()!();
  now = 45;
  frames.shift()!();
  assert.deepEqual(samples, [["agent", 25]]);
  timer.start("projects")();
  frames.shift()!();
  visible = false;
  frames.shift()!();
  assert.equal(samples.length, 1);
});

test("page labels never include a chat's id", () => {
  assert.equal(pageName({ chat: { session: "private" } }), "chat");
  assert.equal(pageName(null), "pane");
  assert.equal(pageName("chats"), "chats");
  assert.equal(pageName("invite-phone"), "invite-phone");
  assert.equal(pageName("appperms"), "appperms");
});
