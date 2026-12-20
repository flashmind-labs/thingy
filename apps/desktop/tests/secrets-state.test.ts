import test from "node:test";
import assert from "node:assert/strict";
import { checkAdd, checkEdit, hostsText, nameProblem, parseHosts, refusal, withSaved, without, withoutAlways, type Secret } from "../src/settings/secrets-state.ts";

const secret = (name: string, hosts: string[] = ["api.example.com"], always: string[] = []): Secret => ({ name, hosts, created_at: 1, updated_at: 2, unreadable: false, always });

test("hosts split on commas and new lines, trimmed, lowercased and each once", () => {
  assert.deepEqual(parseHosts(" api.example.com, *.Example.com\n\napi.example.com ,"), ["api.example.com", "*.example.com"]);
  assert.deepEqual(parseHosts(" , \n"), []);
  assert.equal(hostsText(["a.example.com", "*.example.com"]), "a.example.com, *.example.com");
});

test("a name is an environment variable the user does not have yet", () => {
  assert.equal(nameProblem("EXAMPLE_TOKEN_2", []), null);
  assert.equal(nameProblem("", []), "Enter a name.");
  for (const bad of ["example_token", "2FA", "_X", "MY-TOKEN", "MY TOKEN"]) assert.match(nameProblem(bad, []) ?? "", /Capital letters/);
  assert.equal(nameProblem("EXAMPLE_TOKEN", [secret("EXAMPLE_TOKEN")]), "You already have EXAMPLE_TOKEN.");
});

test("the add form checks name, value and hosts in turn, and sends them tidied", () => {
  assert.deepEqual(checkAdd({ name: " EXAMPLE_TOKEN ", value: " fake-value\n", hosts: "api.example.com\n*.example.com" }, []),
    { kind: "send", request: { name: "EXAMPLE_TOKEN", value: "fake-value", hosts: ["api.example.com", "*.example.com"] } });
  assert.deepEqual(checkAdd({ name: "bad", value: "", hosts: "" }, []), { kind: "invalid", error: { field: "name", message: "Capital letters, digits and _, starting with a letter." } });
  assert.deepEqual(checkAdd({ name: "OK", value: "  ", hosts: "" }, []), { kind: "invalid", error: { field: "value", message: "Enter the secret's value." } });
  assert.deepEqual(checkAdd({ name: "OK", value: "fake", hosts: " , " }, []), { kind: "invalid", error: { field: "hosts", message: "Allow at least one host." } });
  // Spaces instead of commas run hosts together.
  assert.equal(checkAdd({ name: "OK", value: "fake", hosts: "a.example.com b.example.com" }, []).kind, "invalid");
});

test("an edit sends only what changed, and an empty value keeps the old one", () => {
  const saved = secret("EXAMPLE_TOKEN", ["api.example.com", "*.example.com"]);
  assert.deepEqual(checkEdit(saved, { hosts: "*.example.com, API.example.com", value: "" }), { kind: "unchanged" });
  assert.deepEqual(checkEdit(saved, { hosts: hostsText(saved.hosts), value: " fake-new " }), { kind: "send", request: { name: "EXAMPLE_TOKEN", hosts: null, value: "fake-new" } });
  assert.deepEqual(checkEdit(saved, { hosts: "api.example.com", value: "" }), { kind: "send", request: { name: "EXAMPLE_TOKEN", hosts: ["api.example.com"], value: null } });
  assert.deepEqual(checkEdit(saved, { hosts: "", value: "fake" }), { kind: "invalid", error: { field: "hosts", message: "Allow at least one host." } });
});

test("a saved secret takes its place by name, a deleted one leaves", () => {
  const list = [secret("B_TOKEN"), secret("D_TOKEN")];
  assert.deepEqual(withSaved(list, secret("C_TOKEN")).map(s => s.name), ["B_TOKEN", "C_TOKEN", "D_TOKEN"]);
  const changed = withSaved(list, secret("B_TOKEN", ["x.example.com"]));
  assert.deepEqual(changed.map(s => [s.name, s.hosts]), [["B_TOKEN", ["x.example.com"]], ["D_TOKEN", ["api.example.com"]]]);
  assert.deepEqual(without(list, "B_TOKEN").map(s => s.name), ["D_TOKEN"]);
  assert.deepEqual(refusal("bad request: a name Thingy sets"), { field: "form", message: "a name Thingy sets" });
});

test("an edit keeps the Always hosts it still lists, and Remove takes back one", () => {
  const list = [secret("B_TOKEN", ["api.example.com", "*.example.com"], ["api.example.com", "*.example.com"]), secret("D_TOKEN", ["api.example.com"], ["api.example.com"])];
  const narrowed = withSaved(list, secret("B_TOKEN", ["*.example.com"]));
  assert.deepEqual(narrowed.map(s => [s.name, s.always]), [["B_TOKEN", ["*.example.com"]], ["D_TOKEN", ["api.example.com"]]]);
  const added = withSaved([], secret("C_TOKEN"));
  assert.deepEqual(added[0]?.always, []);
  assert.deepEqual(withoutAlways(list, "B_TOKEN", "api.example.com").map(s => s.always), [["*.example.com"], ["api.example.com"]]);
});
