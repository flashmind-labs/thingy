import assert from "node:assert/strict";
import test from "node:test";
import * as ed from "@noble/ed25519";
import { bytesToHex, hexToBytes } from "@noble/hashes/utils.js";
import { getIdentity, resetIdentity, signSessionStart } from "../src/web/identity.ts";

test("browser Ed25519 identity signs SessionStart matching server format", async () => {
  const id = await getIdentity();
  assert.equal(id.publicBytes.length, 32);
  assert.equal(id.publicHex.length, 64);
  assert.deepEqual(hexToBytes(id.publicHex), id.publicBytes);

  const serverSecret = ed.utils.randomSecretKey();
  const serverPub = await ed.getPublicKeyAsync(serverSecret);
  const serverHex = bytesToHex(serverPub);
  const at = 1_766_700_000;

  const start = await signSessionStart(id, serverHex, at);
  assert.equal(start.key, id.publicHex);
  assert.equal(start.at, at);
  assert.equal(start.signature.length, 64);

  // Reconstruct thingy_proto::http::session_message(server, key, at)
  const prefix = new TextEncoder().encode("thingy-session/1\0");
  const expected = new Uint8Array(prefix.length + 32 + 32 + 8);
  expected.set(prefix, 0);
  expected.set(serverPub, prefix.length);
  expected.set(id.publicBytes, prefix.length + 32);
  new DataView(expected.buffer, prefix.length + 64, 8).setBigUint64(0, BigInt(at), false);

  const ok = await ed.verifyAsync(start.signature, expected, id.publicBytes);
  assert.equal(ok, true);

  const rotated = await resetIdentity();
  assert.notEqual(rotated.publicHex, id.publicHex);
});
