import test from "node:test";
import assert from "node:assert/strict";
import { assistantHome, thingyViews, keyHidden, pageHidden, signInWay } from "../src/settings/subscription.ts";

test("with no account the Thingy group lists Settings alone", () => {
  const views = [{ view: "memories" }, { view: "routines" }, { view: "settings" }];
  assert.deepEqual(thingyViews(views, false), [{ view: "settings" }]);
  assert.equal(thingyViews(views, true).length, 3);
});

test("a hosted server signs in through the browser, any other starts the account here", () => {
  assert.equal(signInWay(true), "browser");
  assert.equal(signInWay(false), "here");
});

test("with no account the assistant's keys and pages do nothing", () => {
  for (const key of ["m", "j", "l", "g", "k"]) {
    assert.equal(keyHidden(key, false), true, key);
    assert.equal(keyHidden(key, true), false, key);
  }

  for (const key of ["n", ",", "q"]) assert.equal(keyHidden(key, false), false, key);

  for (const page of ["chats", "memories", "routines", "skills", "apps"] as const) {
    assert.equal(pageHidden(page, false), true, page);
    assert.equal(pageHidden(page, true), false, page);
  }

  assert.equal(pageHidden({ chat: { session: null } }, false), true);
  assert.equal(pageHidden({ group: { id: "g" } }, false), true);
  // Signing in and Settings open with no account.
  for (const page of ["link", "invite", "revoked", "settings"] as const) assert.equal(pageHidden(page, false), false, page);
  assert.equal(pageHidden(null, false), false);
});

test("the window's home is a new chat once signed in, else the page that signs in", () => {
  assert.deepEqual(assistantHome("linked"), { chat: { session: null } });
  assert.equal(assistantHome("unlinked"), "link");
  assert.equal(assistantHome("revoked"), "revoked");
});
