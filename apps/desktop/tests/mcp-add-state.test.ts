import test from "node:test";
import assert from "node:assert/strict";
import { nameAfterUrl, nameFromUrl } from "../src/settings/mcp-add-state.ts";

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
