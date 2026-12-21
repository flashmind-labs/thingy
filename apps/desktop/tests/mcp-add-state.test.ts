import test from "node:test";
import assert from "node:assert/strict";
import { SUGGESTED_APPS, addRow, authDraftOf, authSummary, availableSuggestedApps, checkAuth, checkDraft, checkServerName, chooseAuth, editRow, emptyAuth, emptyDraft, joinCommandLine, nameAfterCommand, nameAfterUrl, nameFromCommand, nameFromUrl, processLine, removeRow, serverIcon, serverSubtitle, splitCommandLine, suggestedAppPayload } from "../src/settings/mcp-add-state.ts";
import type { McpServer } from "../src/settings/apps.ts";

test("a server's name comes from the first label of its host", () => {
  assert.equal(nameFromUrl("https://notes.example.com/mcp"), "Notes");
  assert.equal(nameFromUrl("https://example.com/mcp"), "Example");
  assert.equal(nameFromUrl("notes.example.com/mcp"), "Notes");
  assert.equal(nameFromUrl("http://notes:8080/mcp"), "Notes");
});

test("a leading generic label is skipped", () => {
  assert.equal(nameFromUrl("https://mcp.example.com"), "Example");
  assert.equal(nameFromUrl("https://www.example.com/mcp"), "Example");
  assert.equal(nameFromUrl("https://api.mcp.example.com/mcp"), "Example");
  assert.equal(nameFromUrl("https://mcp.com/"), "Mcp");
});

test("addresses and localhost give no name", () => {
  for (const url of ["http://127.0.0.1:8080/mcp", "https://[::1]:8443/mcp", "http://localhost:3000/mcp", "", "https://", "not a url at all"]) {
    assert.equal(nameFromUrl(url), "", url);
  }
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

test("a joined command line reads back the same words", () => {
  const words = ["node", "server.js", "--dir", "/srv/my files", "it's", "", "a\"b"];
  const line = joinCommandLine(words[0] ?? "", words.slice(1));
  assert.equal(line.startsWith("node server.js --dir '/srv/my files'"), true);
  assert.deepEqual(splitCommandLine(line), { kind: "words", words });
});

test("a stdio server is named after the package it runs", () => {
  assert.equal(nameFromCommand("npx -y @modelcontextprotocol/server-filesystem ~/Documents"), "Filesystem");
  assert.equal(nameFromCommand("uvx mcp-server-git --repository ."), "Git");
  assert.equal(nameFromCommand("npx -y github-mcp-server@1.2.0"), "Github");
  assert.equal(nameFromCommand("uv run weather.py"), "Weather");
  assert.equal(nameFromCommand("/usr/local/bin/notes-mcp --stdio"), "Notes");
  assert.equal(nameFromCommand("docker run -i --rm mcp/fetch"), "Fetch");
  assert.equal(nameFromCommand("npx -y"), "");
  assert.equal(nameFromCommand("npx 'open"), "");
  assert.equal(nameAfterCommand({ name: "Mine", nameTyped: true }, "uvx mcp-server-git"), "Mine");
  assert.equal(nameAfterCommand({ name: "Old", nameTyped: false }, "uvx mcp-server-git"), "Git");
});

test("rows keep their ids as they are added, edited and removed", () => {
  const two = addRow(addRow([]));
  assert.deepEqual(two.map(row => row.id), [1, 2]);
  const edited = editRow(two, 2, "name", "X-API-Key");
  assert.equal(edited[1]?.name, "X-API-Key");
  assert.deepEqual(addRow(removeRow(edited, 1)).map(row => row.id), [2, 3]);
  assert.equal(chooseAuth(emptyAuth(), "headers").headers.length, 1);
  assert.equal(chooseAuth({ ...emptyAuth(), headers: edited }, "headers").headers.length, 2);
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

test("a rename sends the trimmed name, or says what to fix", () => {
  assert.deepEqual(checkServerName("  Work notes ", "Notes"), { kind: "ok", value: "Work notes" });
  assert.equal(checkServerName(" Notes ", "Notes"), null);
  assert.deepEqual(checkServerName("   ", "Notes"), { kind: "invalid", field: "name", message: "Type a name" });
  assert.deepEqual(checkServerName("x".repeat(61), "Notes"), { kind: "invalid", field: "name", message: "Keep it to 60 characters" });
  assert.deepEqual(checkServerName("é".repeat(60), "Notes"), { kind: "ok", value: "é".repeat(60) });
  assert.deepEqual(checkServerName("!!!", "Notes"), { kind: "invalid", field: "name", message: "Use at least one letter or digit" });
  assert.deepEqual(checkServerName("Ünïcode 2", "Notes"), { kind: "ok", value: "Ünïcode 2" });
});

test("a proxy is used from the first connection and rejects OAuth", () => {
  const draft = { ...emptyDraft(), name: "Notes", url: "https://example.com/mcp", proxy: "socks5h://proxy.example.com" };
  assert.deepEqual(checkDraft(draft), { kind: "ok", value: { name: draft.name, transport: { kind: "proxied_http", url: draft.url, proxy: draft.proxy, auth: { kind: "none" } } } });
  assert.equal(checkDraft({ ...draft, auth: { ...draft.auth, choice: "oauth" } }).kind, "invalid");
});

test("missing MCP icons fall back to the main site's favicon", () => {
  const transport: McpServer["transport"] = { kind: "http", auth: { kind: "none" } };
  const server = { url: "https://mcp.stripe.com/", icon_url: null, transport };
  assert.equal(serverIcon(server), "https://stripe.com/favicon.ico");
  assert.equal(serverIcon({ ...server, icon_url: "other.svg" }), "other.svg");
  assert.equal(serverIcon({ ...server, url: "https://mcp.example.co.uk/path?key=example" }), "https://example.co.uk/favicon.ico");
  assert.equal(serverIcon({ ...server, transport: { ...transport, proxy: "https://proxy.example.com" } }), null);

  for (const url of ["", "https://mcp.co.uk", "https://mcp.internal", "https://mcp.team.example.com", "https://api.example.com"]) {
    assert.equal(serverIcon({ ...server, url }), null);
  }
});

test("suggested apps hide already-added URLs and connect with OAuth", () => {
  assert.deepEqual(availableSuggestedApps(null), []);
  assert.deepEqual(availableSuggestedApps([]).map(app => app.slug), SUGGESTED_APPS.map(app => app.slug));

  const added: McpServer[] = [
    { id: "composio", name: "Composio", url: "https://connect.composio.dev/mcp/", connected: true, sign_in: true, tools: [], icon_url: null, transport: null, process: null },
    { id: "github", name: "GitHub", url: "https://API.GITHUBCOPILOT.COM/mcp", connected: true, sign_in: true, tools: [], icon_url: null, transport: null, process: null },
  ];
  assert.deepEqual(availableSuggestedApps(added).map(app => app.slug), ["linear", "notion", "stripe"]);

  const composio = SUGGESTED_APPS[0];
  assert.deepEqual(suggestedAppPayload(composio), {
    name: "Composio",
    transport: { kind: "http", url: "https://connect.composio.dev/mcp", auth: { kind: "oauth" } },
  });
});
