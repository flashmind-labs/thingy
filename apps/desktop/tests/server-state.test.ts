import test from "node:test";
import assert from "node:assert/strict";
import { assistantFooter, linkChip, serverKind, serverView, signedOutFooter } from "../src/settings/server-state.ts";

test("a signed out Mac is signed out whatever else is known", () => {
  for (const link of ["unlinked", "linked", "revoked"] as const) {
    for (const reach of [null, "none", "answered", "unreachable"] as const) assert.equal(serverKind(link, true, reach), "signed-out");
  }
});

test("a linked Mac is signed in unless the server did not answer", () => {
  assert.equal(serverKind("linked", false, null), "signed-in");
  assert.equal(serverKind("linked", false, "answered"), "signed-in");
  assert.equal(serverKind("linked", false, "unreachable"), "unreachable");
});

test("a Mac with no account, or removed from it, has nothing to sign out of", () => {
  assert.equal(serverKind("unlinked", false, null), "no-account");
  assert.equal(serverKind("revoked", false, "answered"), "no-account");
});

test("not reachable offers Try again and Sign out, with no devices to list", () => {
  const v = serverView("unreachable");
  assert.deepEqual(v.actions, ["retry", "sign-out"]);
  assert.equal(v.devices, false);
  assert.equal(v.dot, "bad");
});

test("signed out offers only Sign in, and says what is off", () => {
  const v = serverView("signed-out");
  assert.deepEqual(v.actions, ["sign-in"]);
  assert.equal(v.devices, false);
  assert.equal(v.dot, "off");
  assert.match(v.note, /off until you sign in/);
});

test("the bar says Signed out where it says No subscription for a Mac with no account", () => {
  assert.deepEqual(linkChip(true, "unlinked", true), ["off", "Signed out"]);
  assert.deepEqual(linkChip(true, "unlinked", false), ["off", "No subscription"]);
  assert.deepEqual(linkChip(true, "revoked", false), ["bad", "Removed"]);
  assert.equal(linkChip(true, "linked", false), null);
  // With no server there is nothing to say.
  for (const link of ["unlinked", "revoked", "linked"] as const) assert.equal(linkChip(false, link, true), null);
});

test("the sidebar footer leads to Sign in only while signed out", () => {
  assert.deepEqual(signedOutFooter(true, true), { text: "Signed out", action: "Sign in" });
  assert.equal(signedOutFooter(true, false), null);
  assert.equal(signedOutFooter(false, true), null);
});

test("the sidebar footer says whether the app is signed in", () => {
  assert.deepEqual(assistantFooter("linked"), { text: "Signed in", dot: "on", action: null });
  assert.deepEqual(assistantFooter("unlinked"), { text: "Not signed in", dot: "off", action: "signin" });
  assert.deepEqual(assistantFooter("revoked"), { text: "Removed", dot: "bad", action: null });
});
