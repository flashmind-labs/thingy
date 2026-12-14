import { answers, calls } from "./bar-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { invoke } from "../src/ui/tauri.ts";

test("ordinary commands do not send extra logging calls by default", async () => {
  calls.length = 0;
  answers.list_sessions = [];
  await invoke("list_sessions", { query: "private text", token: "private token" });
  const logs = calls.filter(call => call.cmd === "log_webview")
    .map(call => (call.args as { message: string }).message)
    .filter(message => message.startsWith("command trace:"));
  assert.equal(logs.length, 0);
  assert.equal(calls.filter(call => call.cmd === "list_sessions").length, 1);
});
