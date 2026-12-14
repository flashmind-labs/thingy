import assert from "node:assert/strict";
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign as nodeSign, verify } from "node:crypto";
import { test } from "node:test";
import { allowed, visitor, type KeyFetcher } from "../src/access.ts";
import { base64url, fromBase64url, signingKey, signToken } from "../src/token.ts";
import worker, { type Env } from "../src/worker.ts";

const TEAM = "example.cloudflareaccess.com", AUD = "aud-example";
const SECRET = "11".repeat(32);

/// An Access token as Cloudflare signs it, and the key set that checks it.
function access(claims: Record<string, unknown>, kid = "key-1") {
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const part = (value: unknown) => base64url(new TextEncoder().encode(JSON.stringify(value)));
  const signed = `${part({ alg: "RS256", kid })}.${part(claims)}`;
  const jwt = `${signed}.${base64url(nodeSign("sha256", Buffer.from(signed), privateKey))}`;
  const keys: KeyFetcher = async () => [{ ...publicKey.export({ format: "jwk" }), kty: "RSA", kid: "key-1" }];

  return { jwt, keys };
}

const now = 1_800_000_000;
const good = { iss: `https://${TEAM}`, aud: [AUD], exp: now + 60, email: "Ana@Example.com" };

test("a token verifies as Ed25519 over the payload's characters, the way the server reads it", async () => {
  const key = await signingKey(SECRET);
  assert.ok(key);
  const token = await signToken({ v: 1, code: "c".repeat(43), sub: "ana@example.com", email: "ana@example.com", name: null, exp: now }, key);
  const [payload, signature] = token.split(".");
  assert.ok(payload && signature && !token.includes("="));

  // The public key of the all-0x11 secret, from its PKCS#8 form.
  const pkcs8 = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), Buffer.from(SECRET, "hex")]);
  const publicKey = createPublicKey(createPrivateKey({ key: pkcs8, format: "der", type: "pkcs8" }));
  assert.equal(verify(null, Buffer.from(payload), publicKey, Buffer.from(fromBase64url(signature) ?? [])), true);
  assert.deepEqual(JSON.parse(Buffer.from(fromBase64url(payload) ?? []).toString()), { v: 1, code: "c".repeat(43), sub: "ana@example.com", email: "ana@example.com", name: null, exp: now });
});

test("a signing key must be 32 bytes of hex", async () => {
  assert.equal(await signingKey("abc"), null);
  assert.equal(await signingKey(""), null);
});

test("an Access token names its visitor only when the signature, issuer, audience and time all hold", async () => {
  const config = { teamDomain: TEAM, audience: AUD };
  const { jwt, keys } = access(good);
  assert.deepEqual(await visitor(jwt, config, now, keys), { email: "ana@example.com", name: null });

  assert.equal(await visitor(null, config, now, keys), null);
  assert.equal(await visitor(jwt, config, now + 120, keys), null, "expired");
  assert.equal(await visitor(jwt, { teamDomain: TEAM, audience: "another-app" }, now, keys), null, "another application");
  assert.equal(await visitor(jwt, { teamDomain: TEAM, audience: "" }, now, keys), null, "no audience configured");
  assert.equal(await visitor(access({ ...good, iss: "https://other.example" }).jwt, config, now, keys), null, "signed by another key");

  const other = access({ ...good, iss: "https://other.example" });
  assert.equal(await visitor(other.jwt, config, now, other.keys), null, "another issuer");

  const tampered = `${jwt.split(".")[0]}.${base64url(new TextEncoder().encode(JSON.stringify({ ...good, email: "eve@example.com" })))}.${jwt.split(".")[2]}`;
  assert.equal(await visitor(tampered, config, now, keys), null, "changed after signing");
});

test("only listed email domains pass, whole domain and any case", () => {
  assert.equal(allowed("ana@example.com", "example.com"), true);
  assert.equal(allowed("ana@EXAMPLE.com", " example.org , Example.com "), true);
  assert.equal(allowed("ana@notexample.com", "example.com"), false);
  assert.equal(allowed("ana@example.com.evil.test", "example.com"), false);
  assert.equal(allowed("example.com", "example.com"), false);
  assert.equal(allowed("ana@example.com", ""), false);
});

const env: Env = { TEAM_DOMAIN: TEAM, ACCESS_AUD: AUD, ALLOWED_DOMAINS: "example.com", APP_SCHEME: "thingy", SIGNING_KEY: SECRET };

test("the website refuses a request Access did not sign, and never signs on a GET", async () => {
  const code = "c".repeat(43);
  const bare = await worker.fetch(new Request(`https://login.example.com/login?code=${code}&device=Laptop`), env);
  assert.equal(bare.status, 401);

  const forged = await worker.fetch(new Request(`https://login.example.com/login?code=${code}&device=Laptop`, { headers: { "cf-access-jwt-assertion": "a.b.c" } }), env);
  assert.equal(forged.status, 401);
  assert.equal((await forged.text()).includes("thingy://"), false);

  const home = await worker.fetch(new Request("https://login.example.com/"), env);
  assert.equal(home.status, 200);
  assert.equal(home.headers.get("cache-control"), "no-store");
});
