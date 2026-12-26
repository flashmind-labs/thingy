import test from "node:test";
import assert from "node:assert/strict";
import { authDraftOf, authSummary, checkAuth, checkDraft, emptyAuth, emptyDraft, proxyDraftOf, nameAfterUrl, nameFromUrl, processLine, serverSubtitle, splitCommandLine } from "../src/settings/mcp-add-state.ts";
import type { McpServer } from "../src/settings/apps.ts";

test("a server's name comes from the first label of its host", () => {
  assert.equal(nameFromUrl("https://notes.example.com/mcp"), "Notes");
  assert.equal(nameFromUrl("https://example.com/mcp"), "Example");
  assert.equal(nameFromUrl("notes.example.com/mcp"), "Notes");
  assert.equal(nameFromUrl("http://notes:8080/mcp"), "Notes");
});

test("a name the user typed is kept when the URL changes", () => {
  assert.equal(nameAfterUrl({ name: "", nameTyped: false }, "https://notes.example.com"), "Notes");
  assert.equal(nameAfterUrl({ name: "Notes", nameTyped: false }, "https://todo.example.com"), "Todo");
  assert.equal(nameAfterUrl({ name: "My notes", nameTyped: true }, "https://todo.example.com"), "My notes");
  assert.equal(nameAfterUrl({ name: "", nameTyped: true }, "https://todo.example.com"), "");
});

test("a command line splits like a shell splits it, without expanding anything", () => {
  assert.deepEqual(splitCommandLine("npx -y @modelcontextprotocol/server-filesystem ~/Documents"), { kind: "words", words: ["npx", "-y", "@modelcontextprotocol/server-filesystem", "~/Documents"] });
  assert.deepEqual(splitCommandLine(`  run  "two words" 'single $HOME' a\\ b ""  `), { kind: "words", words: ["run", "two words", "single $HOME", "a b", ""] });
  assert.deepEqual(splitCommandLine(`say "a \\"quote\\" and \\n" it's`), { kind: "unclosed", quote: "'" });
  assert.deepEqual(splitCommandLine(`say "a \\"quote\\" and \\n"`), { kind: "words", words: ["say", `a "quote" and \\n`] });
  assert.deepEqual(splitCommandLine(`open "half`), { kind: "unclosed", quote: "\"" });
  assert.deepEqual(splitCommandLine("pre'fix'\"ed\""), { kind: "words", words: ["prefixed"] });
  assert.deepEqual(splitCommandLine(""), { kind: "words", words: [] });
});

test("the auth fields send only what their method needs", () => {
  const auth = { ...emptyAuth(), token: " t ", user: " jo ", password: "pw", headers: [{ id: 1, name: " X-API-Key ", value: "k" }, { id: 2, name: "", value: "" }] };
  assert.deepEqual(checkAuth({ ...auth, choice: "none" }), { kind: "ok", value: { kind: "none" } });
  assert.deepEqual(checkAuth({ ...auth, choice: "oauth" }), { kind: "ok", value: { kind: "oauth" } });
  assert.deepEqual(checkAuth({ ...auth, choice: "bearer" }), { kind: "ok", value: { kind: "bearer", token: "t" } });
  assert.deepEqual(checkAuth({ ...auth, choice: "headers" }), { kind: "ok", value: { kind: "headers", headers: [{ name: "X-API-Key", value: "k" }] } });
  assert.deepEqual(checkAuth({ ...auth, choice: "basic" }), { kind: "ok", value: { kind: "basic", user: "jo", password: "pw" } });

  assert.equal(checkAuth({ ...auth, choice: "bearer", token: " " }).kind, "invalid");
  assert.deepEqual(checkAuth({ ...auth, choice: "headers", headers: [] }), { kind: "invalid", field: "headers", message: "Add a header" });
  assert.deepEqual(checkAuth({ ...auth, choice: "headers", headers: [{ id: 1, name: "", value: "k" }] }), { kind: "invalid", field: "headers", message: "Give each header a name" });
  assert.deepEqual(checkAuth({ ...auth, choice: "headers", headers: [{ id: 1, name: "X", value: "" }] }), { kind: "invalid", field: "headers", message: "Fill in each header's value" });
  assert.equal(checkAuth({ ...auth, choice: "basic", user: "" }).kind, "invalid");
});

test("the add form sends an HTTP or a stdio transport", () => {
  assert.deepEqual(checkDraft({ ...emptyDraft(), name: " Notes ", url: " https://notes.example/mcp " }), { kind: "ok", value: { name: "Notes", transport: { kind: "http", url: "https://notes.example/mcp", auth: { kind: "none" } } } });
  const stdio = { ...emptyDraft(), via: "stdio" as const, name: "Files", line: "npx -y pkg '/srv/my files'", env: [{ id: 1, name: "KEY", value: "v" }, { id: 2, name: " ", value: "" }], place: "server" as const };
  assert.deepEqual(checkDraft(stdio), { kind: "ok", value: { name: "Files", transport: { kind: "stdio", command: "npx", args: ["-y", "pkg", "/srv/my files"], env: [{ name: "KEY", value: "v" }], place: "server" } } });
  assert.deepEqual(checkDraft({ ...stdio, line: "npx 'pkg" }), { kind: "invalid", field: "line", message: "Close the single quote" });
  assert.equal(checkDraft({ ...stdio, line: " " }).kind, "invalid");
  assert.deepEqual(checkDraft({ ...stdio, name: "" }), { kind: "invalid", field: "name", message: "Name" });
  assert.deepEqual(checkDraft({ ...emptyDraft(), name: "Notes" }), { kind: "invalid", field: "url", message: "Server URL" });
});

test("a listed server says how it connects without secrets", () => {
  const server: McpServer = { id: "s", name: "S", url: "https://notes.example/mcp", connected: true, sign_in: false, tools: [], icon_url: null, transport: null, process: null };
  assert.equal(serverSubtitle(server), "notes.example");
  assert.equal(serverSubtitle({ ...server, url: "npx pkg", transport: { kind: "stdio", command: "npx", args: ["-y", "my pkg"], env: [], place: "mac" } }), "npx -y 'my pkg'");
  assert.equal(authSummary({ kind: "headers", names: ["X-API-Key", "X-Org"] }), "Custom headers: X-API-Key, X-Org");
  assert.equal(authSummary({ kind: "basic", user: "jo" }), "Basic, as jo");
  assert.deepEqual(authDraftOf({ kind: "headers", names: ["X-API-Key"] }).headers, [{ id: 1, name: "X-API-Key", value: "" }]);
  assert.equal(authDraftOf({ kind: "unknown" }).choice, "none");
  assert.deepEqual(processLine({ kind: "stopped" }), { kind: "note", text: "Starts when needed" });
  assert.deepEqual(processLine({ kind: "failed", reason: "npx: not found" }), { kind: "error", text: "npx: not found" });
});

test("a proxy is used from the first connection and rejects OAuth", () => {
  const draft = { ...emptyDraft(), name: "Notes", url: "https://example.com/mcp", proxy: { kind: "custom", url: "socks5h://proxy.example.com" } } as const;
  assert.deepEqual(checkDraft(draft), { kind: "ok", value: { name: draft.name, transport: { kind: "proxied_http", url: draft.url, proxy: draft.proxy.url, auth: { kind: "none" } } } });
  assert.equal(checkDraft({ ...draft, auth: { ...draft.auth, choice: "oauth" } }).kind, "invalid");
});

test("the proxy choice picks the transport", () => {
  const draft = { ...emptyDraft(), name: "NAS", url: "http://nas.home.ray:8000/mcp" };
  const auth = { kind: "none" } as const;
  assert.deepEqual(checkDraft(draft), { kind: "ok", value: { name: "NAS", transport: { kind: "http", url: draft.url, auth } } });
  assert.deepEqual(checkDraft({ ...draft, proxy: { kind: "rayfish" } }), { kind: "ok", value: { name: "NAS", transport: { kind: "rayfish_http", url: draft.url, auth } } });
  assert.deepEqual(checkDraft({ ...draft, proxy: { kind: "custom", url: " " } }), { kind: "invalid", field: "proxy", message: "Type the proxy URL" });
  assert.equal(checkDraft({ ...draft, proxy: { kind: "rayfish" }, auth: { ...draft.auth, choice: "oauth" } }).kind, "invalid");
});

test("a server's proxy is read back as a choice", () => {
  const http = { kind: "http", auth: { kind: "none" } } as const;
  assert.deepEqual(proxyDraftOf(http), { kind: "none" });
  assert.deepEqual(proxyDraftOf({ ...http, proxy: "Rayfish", rayfish: true }), { kind: "rayfish" });
  assert.deepEqual(proxyDraftOf({ ...http, proxy: "https://proxy.example.com" }), { kind: "custom", url: "" });
});
