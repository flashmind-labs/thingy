import test from "node:test";
import assert from "node:assert/strict";
import {
  botInitials,
  changesBots,
  emptyBotDraft,
  splitChatsByBot,
  toggleItem,
  validateBotDraft,
} from "../src/lists/bots-state.ts";

test("botInitials produces one or two uppercase letters", () => {
  assert.equal(botInitials("Inbox Triage"), "IT");
  assert.equal(botInitials("Research"), "RE");
  assert.equal(botInitials("  "), "B");
});

test("validateBotDraft trims fields and rejects missing required fields", () => {
  const missing = validateBotDraft(emptyBotDraft());
  assert.equal(missing.kind, "error");

  const valid = validateBotDraft({
    ...emptyBotDraft(),
    name: "  Release Watch  ",
    description: "  Tracks new releases  ",
    instructions: "  Summarize breaking changes.  ",
    model: "  openai:gpt-5  ",
    apps: ["github"],
    mcp_servers: ["mcp_docs"],
    builtin_tools: ["memory", "web"],
  });

  assert.equal(valid.kind, "ok");
  if (valid.kind === "ok") {
    assert.equal(valid.name, "Release Watch");
    assert.equal(valid.description, "Tracks new releases");
    assert.equal(valid.instructions, "Summarize breaking changes.");
    assert.equal(valid.model, "openai:gpt-5");
    assert.deepEqual(valid.apps, ["github"]);
    assert.deepEqual(valid.mcp_servers, ["mcp_docs"]);
  }
});

test("splitChatsByBot separates general chats from bot chats", () => {
  const items = [
    { id: "c1", pinned: false, bot_id: null },
    { id: "c2", pinned: false, bot_id: "bot-a" },
    { id: "c3", pinned: false, bot_id: undefined },
    { id: "c4", pinned: false, bot_id: "bot-a" },
    { id: "c5", pinned: false, bot_id: "bot-b" },
    { id: "c6", pinned: true, bot_id: "bot-b" },
  ];
  const { general, byBot } = splitChatsByBot(items);

  assert.deepEqual(general.map(c => c.id), ["c1", "c3"]);
  assert.deepEqual(byBot.get("bot-a")?.map(c => c.id), ["c2", "c4"]);
  assert.deepEqual(byBot.get("bot-b")?.map(c => c.id), ["c5"]);
});

test("toggleItem adds and removes items without mutating input", () => {
  const base = ["memory", "web"];
  assert.deepEqual(toggleItem(base, "files"), ["memory", "web", "files"]);
  assert.deepEqual(toggleItem(base, "web"), ["memory"]);
  assert.deepEqual(base, ["memory", "web"]);
});

test("changesBots is true only for successful bot writes", () => {
  assert.equal(changesBots("create_bot", true), true);
  assert.equal(changesBots("update_bot", true), true);
  assert.equal(changesBots("delete_bot", true), true);
  assert.equal(changesBots("create_bot", false), false);
  assert.equal(changesBots("list_bots", true), false);
  assert.equal(changesBots("call_bot", true), false);
});
