import assert from "node:assert/strict";
import { generateKeyPairSync, sign } from "node:crypto";
import { test } from "node:test";
import { allowed, base64url, caller, type Caller, type KeyFetcher } from "../src/access.ts";
import { answer, type Settings } from "../src/site.ts";
import { open } from "../scripts/sqlite.ts";
import { config, endpoint, work } from "../host/runner.ts";

const TEAM = "example.cloudflareaccess.com", AUD = "aud-example";
const SITE = "https://thingy.example.com";
const KEY = "ab".repeat(32), ADDRESS = `iroh:${"cd".repeat(32)}`;
const settings: Settings = { allowedDomains: "example.com", runnerClient: "runner.access", limit: 2, appScheme: "thingy" };

/// An Access token as Cloudflare signs it, and the key set that checks it.
function access(claims: Record<string, unknown>) {
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const part = (value: unknown) => base64url(new TextEncoder().encode(JSON.stringify(value)));
  const signed = `${part({ alg: "RS256", kid: "key-1" })}.${part(claims)}`;
  const jwt = `${signed}.${base64url(sign("sha256", Buffer.from(signed), privateKey))}`;
  const keys: KeyFetcher = async () => [{ ...publicKey.export({ format: "jwk" }), kty: "RSA", kid: "key-1" }];

  return { jwt, keys };
}

const now = 1_800_000_000;
const good = { iss: `https://${TEAM}`, aud: [AUD], exp: now + 60, email: "Ana@Example.com" };

test("an Access token names its caller only when the signature, issuer, audience and time all hold", async () => {
  const at = { teamDomain: TEAM, audience: AUD };
  const { jwt, keys } = access(good);
  assert.deepEqual(await caller(jwt, at, now, keys), { kind: "person", email: "ana@example.com" });

  assert.equal(await caller(null, at, now, keys), null);
  assert.equal(await caller(jwt, at, now + 120, keys), null, "expired");
  assert.equal(await caller(jwt, { teamDomain: TEAM, audience: "another-app" }, now, keys), null, "another application");
  assert.equal(await caller(jwt, { teamDomain: TEAM, audience: "" }, now, keys), null, "no audience configured");
  assert.equal(await caller(access(good).jwt, at, now, keys), null, "signed by another key");

  const other = access({ ...good, iss: "https://other.example" });
  assert.equal(await caller(other.jwt, at, now, other.keys), null, "another issuer");

  const tampered = `${jwt.split(".")[0]}.${base64url(new TextEncoder().encode(JSON.stringify({ ...good, email: "eve@example.com" })))}.${jwt.split(".")[2]}`;
  assert.equal(await caller(tampered, at, now, keys), null, "changed after signing");
});

test("a service token is the runner, by its client id", async () => {
  const { jwt, keys } = access({ iss: `https://${TEAM}`, aud: [AUD], exp: now + 60, common_name: "runner.access", sub: "" });
  assert.deepEqual(await caller(jwt, { teamDomain: TEAM, audience: AUD }, now, keys), { kind: "runner", client: "runner.access" });
});

test("only the listed email domains are allowed", () => {
  assert.equal(allowed("ana@example.com", "example.com"), true);
  assert.equal(allowed("ana@EXAMPLE.com", " other.example , example.com "), true);
  assert.equal(allowed("ana@example.com.evil.example", "example.com"), false);
  assert.equal(allowed("ana@notexample.com", "example.com"), false);
  assert.equal(allowed("example.com", "example.com"), false);
  assert.equal(allowed("ana@example.com", ""), false);
});

const ana: Caller = { kind: "person", email: "ana@example.com" };
const runner: Caller = { kind: "runner", client: "runner.access" };

function site(db = open()) {
  const ask = (who: Caller | null, path: string, init: RequestInit = {}) => answer(new Request(`${SITE}${path}`, init), db, settings, async () => who);
  const post = (who: Caller | null, path: string, fields: Record<string, string> = {}) =>
    ask(who, path, { method: "POST", headers: { origin: SITE, "content-type": "application/x-www-form-urlencoded" }, body: new URLSearchParams(fields) });
  const said = (body: object) => ask(runner, "/runner/report", { method: "POST", body: JSON.stringify(body) });
  const todo = async () => work(await (await ask(runner, "/runner/work")).json());

  return { ask, post, said, todo };
}

test("an assistant goes from asked for to ready, then is deleted", async () => {
  const { ask, post, said, todo } = site();

  const first = await (await ask(ana, `/?key=${KEY}`)).text();
  assert.match(first, /Create your assistant/);
  assert.ok(first.includes(KEY), "the key the app brought is filled in");

  assert.equal((await post(ana, "/create", { key: ` ${KEY.toUpperCase()} ` })).status, 303);
  assert.match(await (await ask(ana, "/")).text(), /Starting your assistant/);

  const { start } = await todo();
  assert.equal(start.length, 1);
  assert.equal(start[0]?.owner, KEY);
  const id = start[0]?.id ?? "";

  assert.equal((await said({ id, result: "ready", address: ADDRESS })).status, 200);
  const page = await (await ask(ana, "/")).text();
  assert.ok(page.includes(`thingy://assistant?address=${encodeURIComponent(ADDRESS)}`));
  assert.ok(page.includes(ADDRESS));
  assert.deepEqual(await todo(), { start: [], remove: [] });

  assert.match(await (await ask(ana, "/delete")).text(), /cannot be undone/);
  await post(ana, "/delete");
  assert.match(await (await ask(ana, "/")).text(), /Deleting your assistant/);
  assert.deepEqual(await todo(), { start: [], remove: [id] });

  // A late report from the start cannot bring it back.
  await said({ id, result: "ready", address: ADDRESS });
  assert.match(await (await ask(ana, "/")).text(), /Deleting your assistant/);

  await said({ id, result: "removed" });
  assert.match(await (await ask(ana, "/")).text(), /Create your assistant/);
});

test("a failed start shows why and can be tried again", async () => {
  const { ask, post, said, todo } = site();
  await post(ana, "/create", { key: KEY });
  const id = (await todo()).start[0]?.id ?? "";

  await said({ id, result: "failed", error: "<b>no disk</b>" });
  const page = await (await ask(ana, "/")).text();
  assert.match(page, /It did not start/);
  assert.ok(page.includes("&lt;b&gt;no disk&lt;/b&gt;") && !page.includes("<b>no disk"));

  await post(ana, "/retry");
  assert.equal((await todo()).start[0]?.id, id);
});

test("one assistant per email, and no more than the host carries", async () => {
  const { post, todo } = site();
  const as = (email: string): Caller => ({ kind: "person", email });

  await post(ana, "/create", { key: KEY });
  await post(ana, "/create", { key: "ef".repeat(32) });
  assert.deepEqual((await todo()).start.map(wanted => wanted.owner), [KEY]);

  assert.equal((await post(as("bo@example.com"), "/create", { key: KEY })).status, 303);
  assert.equal((await post(as("cy@example.com"), "/create", { key: KEY })).status, 503);
  assert.equal((await todo()).start.length, 2);
});

test("what is not a key, not from this site or not signed in is refused", async () => {
  const { ask, post, todo } = site();

  assert.equal((await post(ana, "/create", { key: "iroh:nonsense" })).status, 400);
  assert.equal((await ask(ana, "/create", { method: "POST", headers: { origin: "https://evil.example" }, body: new URLSearchParams({ key: KEY }) })).status, 403);
  assert.equal((await ask(null, "/")).status, 401);
  assert.equal((await ask({ kind: "person", email: "eve@other.example" }, "/")).status, 403);
  assert.deepEqual(await todo(), { start: [], remove: [] });
});

test("only the runner's own service token reaches the runner's requests", async () => {
  const { ask, said } = site();

  assert.equal((await ask(ana, "/runner/work")).status, 403);
  assert.equal((await ask({ kind: "runner", client: "another.access" }, "/runner/work")).status, 403);
  assert.equal((await ask(runner, "/")).status, 403);
  assert.equal((await said({ id: "../etc", result: "removed" })).status, 400);
  assert.equal((await said({ id: "ab".repeat(8), result: "ready", address: "http://evil.example" })).status, 400);
});

test("the runner takes only well-formed work", () => {
  const id = "ab".repeat(8);
  assert.deepEqual(work({ start: [{ id, owner: KEY }, { id: "../x", owner: KEY }, { id, owner: 'x"\n[login]' }], remove: [{ id }, { id: "a b" }, 7] }), { start: [{ id, owner: KEY }], remove: [id] });
  assert.deepEqual(work(null), { start: [], remove: [] });
});

test("an assistant's config names its owner and keeps its key in its volume", () => {
  const made = config('model = "example:model"\n\n[watchers]\nquiet_minutes = 30\n', KEY);
  assert.equal(made, `secret_key = "/data/iroh-key"\nmodel = "example:model"\n\n[watchers]\nquiet_minutes = 30\n\n[instance]\nowner = "${KEY}"\n`);

  assert.throws(() => config('secret_key = "elsewhere"\n', KEY));
  assert.throws(() => config("model = 1\n[instance]\n", KEY));
});

test("the server's address is read from its link code", () => {
  assert.equal(endpoint(`  Link: thingy://x\n  Server: ${KEY}\n\n`), KEY);
  assert.equal(endpoint("Server: nope"), null);
});
