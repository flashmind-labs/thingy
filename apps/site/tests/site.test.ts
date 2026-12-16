import assert from "node:assert/strict";
import { generateKeyPairSync, sign } from "node:crypto";
import { test } from "node:test";
import { allowed, base64url, caller, type Caller, type KeyFetcher } from "../src/access.ts";
import { answer, registration, type Settings } from "../src/site.ts";
import { open } from "../scripts/sqlite.ts";
import { check, endpoint, running, work } from "../host/runner.ts";

const TEAM = "example.cloudflareaccess.com", AUD = "aud-example";
const SITE = "https://thingy.example.com";
const KEY = "ab".repeat(32), ADDRESS = `iroh:${"cd".repeat(32)}`;
const settings: Settings = { allowedDomains: "example.com", allowedEmails: "", registration: "open", runnerClient: "runner.access", limit: 2, appScheme: "thingy" };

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

test("only the listed email domains and addresses are allowed", () => {
  assert.equal(allowed("ana@example.com", "example.com", ""), true);
  assert.equal(allowed("ana@EXAMPLE.com", " other.example , example.com ", ""), true);
  assert.equal(allowed("ana@example.com.evil.example", "example.com", ""), false);
  assert.equal(allowed("ana@notexample.com", "example.com", ""), false);
  assert.equal(allowed("example.com", "example.com", ""), false);
  assert.equal(allowed("ana@example.com", "", ""), false);

  assert.equal(allowed("Ana@Example.com", "", " bo@other.example, ana@example.com "), true);
  assert.equal(allowed("bo@example.com", "", "ana@example.com"), false);
  assert.equal(allowed("xana@example.com", "", "ana@example.com"), false);
  assert.equal(allowed("cy@other.example", "example.com", "ana@example.com"), false);
  assert.equal(allowed("cy@other.example", "example.com", "cy@other.example"), true);
});

const ana: Caller = { kind: "person", email: "ana@example.com" };
const runner: Caller = { kind: "runner", client: "runner.access" };

function site(db = open(), at: Settings = settings) {
  const ask = (who: Caller | null, path: string, init: RequestInit = {}) => answer(new Request(`${SITE}${path}`, init), db, at, async () => who);
  const post = (who: Caller | null, path: string, fields: Record<string, string> = {}) =>
    ask(who, path, { method: "POST", headers: { origin: SITE, "content-type": "application/x-www-form-urlencoded" }, body: new URLSearchParams(fields) });
  const said = (body: object) => ask(runner, "/runner/report", { method: "POST", body: JSON.stringify(body) });
  const todo = async () => work(await (await ask(runner, "/runner/work")).json());

  return { ask, post, said, todo };
}

test("a browser that hides the origin still uses the buttons", async () => {
  const { ask, todo } = site();
  const sent = await ask(ana, "/create", { method: "POST", headers: { origin: "null", "sec-fetch-site": "same-origin" } });
  assert.equal(sent.status, 303);
  assert.equal((await todo()).start.length, 1);
});

test("an assistant goes from asked for to ready, then is deleted", async () => {
  const { ask, post, said, todo } = site();

  assert.match(await (await ask(ana, "/")).text(), /Create your assistant/);

  assert.equal((await post(ana, "/create")).status, 303);
  assert.match(await (await ask(ana, "/")).text(), /Starting your assistant/);

  const { start } = await todo();
  assert.equal(start.length, 1);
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
  await post(ana, "/create");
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

  await post(ana, "/create");
  await post(ana, "/create");
  assert.equal((await todo()).start.length, 1);

  assert.equal((await post(as("bo@example.com"), "/create")).status, 303);
  assert.equal((await post(as("cy@example.com"), "/create")).status, 503);
  assert.equal((await todo()).start.length, 2);
});

test("what is not from this site or not signed in is refused", async () => {
  const { ask, todo } = site();

  assert.equal((await ask(ana, "/create", { method: "POST", headers: { origin: "https://evil.example" } })).status, 403);
  assert.equal((await ask(ana, "/create", { method: "POST", headers: { origin: "null", "sec-fetch-site": "cross-site" } })).status, 403);
  assert.equal((await ask(ana, "/create", { method: "POST" })).status, 403, "no sign of where it came from");
  assert.equal((await ask(null, "/")).status, 401);
  assert.equal((await ask({ kind: "person", email: "eve@other.example" }, "/")).status, 403);
  assert.deepEqual(await todo(), { start: [], remove: [] });
});

test("with sign-ups closed, only the listed addresses get in and nobody new can create", async () => {
  const db = open();
  await site(db).post(ana, "/create");

  const closed: Settings = { ...settings, allowedDomains: "", allowedEmails: "ana@example.com, bo@example.com", registration: "closed" };
  const { ask, post, said, todo } = site(db, closed);
  const id = (await todo()).start[0]?.id ?? "";
  await said({ id, result: "ready", address: ADDRESS });

  assert.ok((await (await ask(ana, "/")).text()).includes(ADDRESS), "the owner still sees their assistant");
  assert.equal((await post(ana, "/create")).status, 303);
  assert.match(await (await ask(ana, "/delete")).text(), /Sign-ups are closed/);

  const bo: Caller = { kind: "person", email: "bo@example.com" };
  const page = await (await ask(bo, "/")).text();
  assert.match(page, /Sign-ups are closed/);
  assert.ok(!page.includes('action="/create"'));
  assert.equal((await post(bo, "/create")).status, 403);

  assert.equal((await ask({ kind: "person", email: "cy@example.com" }, "/")).status, 403, "the domain alone no longer lets anyone in");
  assert.deepEqual(await todo(), { start: [], remove: [] });
});

test("sign-ups are closed unless the setting opens them", () => {
  assert.equal(registration(undefined), "closed");
  assert.equal(registration(""), "closed");
  assert.equal(registration("yes"), "closed");
  assert.equal(registration(" Open "), "open");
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
  assert.deepEqual(work({ start: [{ id }, { id: "../x" }, { id: 'x"\n[login]' }], remove: [{ id }, { id: "a b" }, 7] }), { start: [{ id }], remove: [id] });
  assert.deepEqual(work(null), { start: [], remove: [] });
});

test("the shared config leaves each assistant's key, database and owner to it", () => {
  check('model = "example:model"\n\n[watchers]\nquiet_minutes = 30\n');

  assert.throws(() => check('secret_key = "elsewhere"\n'));
  assert.throws(() => check('database_url = "postgres://x"\n'));
  assert.throws(() => check("model = 1\n[instance]\n"));
});

test("the server's address is read from its link code", () => {
  assert.equal(endpoint(`  Link: thingy://x\n  Server: ${KEY}\n\n`), KEY);
  assert.equal(endpoint("Server: nope"), null);
});

test("a restart reads how many runs are going on from psql", () => {
  assert.equal(running("2\n"), 2);
  assert.equal(running("0"), 0);
  assert.equal(running("ERROR:  relation \"runs\" does not exist"), null);
});
