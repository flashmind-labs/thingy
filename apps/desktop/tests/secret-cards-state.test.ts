import test from "node:test";
import assert from "node:assert/strict";
import { answerArgs, answered, destination, failed, phaseNotice, type SecretAsk } from "../src/chat/secret-cards-state.ts";

const ask: SecretAsk = { run_id: "run-1", query_id: "q-1", prompt: "Telegram code", session: "mac-3", host: "mac", command: "tgcli login", cwd: "" };

test("the card says which command the secret goes to, where, and in which folder when known", () => {
  assert.equal(destination(ask), "Goes to: tgcli login, on your Mac");
  assert.equal(destination({ ...ask, host: "server", session: "server-1" }), "Goes to: tgcli login, on the server");
  assert.equal(destination({ ...ask, cwd: "/srv/project" }), "Goes to: tgcli login, on your Mac, in /srv/project");
});

test("sending passes the secret with the card's run, query and session; cancelling passes null", () => {
  assert.deepEqual(answerArgs(ask, { kind: "send", secret: "123456" }), { runId: "run-1", queryId: "q-1", session: "mac-3", secret: "123456" });
  assert.deepEqual(answerArgs(ask, { kind: "cancel" }), { runId: "run-1", queryId: "q-1", session: "mac-3", secret: null });
});

test("an answered card says what became of it, never the secret", () => {
  const sent = answered({ kind: "send", secret: "hunter2" }, true);
  assert.deepEqual(sent, { kind: "sent" });
  assert.equal(phaseNotice(sent), "Sent");
  assert.equal(phaseNotice(answered({ kind: "send", secret: "hunter2" }, false)), "The command was no longer waiting for it");
  assert.equal(phaseNotice(answered({ kind: "cancel" }, true)), "Cancelled");
  assert.equal(phaseNotice(answered({ kind: "cancel" }, false)), "Cancelled");
});

test("a failed answer leaves the card asking, with the error", () => {
  const phase = failed("the Mac session ended");
  assert.deepEqual(phase, { kind: "asking", error: "It did not go through: the Mac session ended" });
  assert.equal(phaseNotice(phase), null);
  assert.equal(phaseNotice({ kind: "sending" }), null);
});
