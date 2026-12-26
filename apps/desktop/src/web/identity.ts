// Browser device identity: a 32-byte Ed25519 keypair persisted in IndexedDB
// (with localStorage fallback), matching thingy-server's iroh::EndpointId format.
import * as ed from "@noble/ed25519";
import { sha512 } from "@noble/hashes/sha2.js";

// Provide pure-JS SHA-512 so Ed25519 works on non-HTTPS origins (e.g. LAN/mesh HTTP)
// where `crypto.subtle` is unavailable.
ed.hashes.sha512 = sha512;

const DB_NAME = "thingy-web";
const STORE_NAME = "kv";
const KEY_ID = "device-secret-key-v1";
const FALLBACK_STORAGE_KEY = "thingy.web.deviceSecretKey.v1";
const SESSION_CONTEXT = new TextEncoder().encode("thingy-session/1\0");
const LINK_CONTEXT = new TextEncoder().encode("thingy-link/1");

export interface DeviceIdentity {
  secret: Uint8Array;
  publicBytes: Uint8Array;
  publicHex: string;
}

let cached: Promise<DeviceIdentity> | null = null;

export function bytesToHex(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i]!.toString(16).padStart(2, "0");
  }
  return out;
}

export function hexToBytes(hex: string): Uint8Array {
  const clean = hex.trim().toLowerCase();
  if (clean.length % 2 !== 0 || !/^[0-9a-f]+$/.test(clean)) {
    throw new Error("invalid hex string");
  }
  const out = new Uint8Array(clean.length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = Number.parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

async function openDb(): Promise<IDBDatabase | null> {
  if (typeof indexedDB === "undefined") return null;
  return new Promise(resolve => {
    try {
      const req = indexedDB.open(DB_NAME, 1);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(STORE_NAME)) {
          db.createObjectStore(STORE_NAME);
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
}

async function readStoredSecret(): Promise<Uint8Array | null> {
  const db = await openDb();
  if (db) {
    const value = await new Promise<unknown>(resolve => {
      try {
        const tx = db.transaction(STORE_NAME, "readonly");
        const req = tx.objectStore(STORE_NAME).get(KEY_ID);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => resolve(null);
      } catch {
        resolve(null);
      }
    });
    db.close();
    if (value instanceof Uint8Array && value.length === 32) return value;
    if (typeof value === "string" && value.length === 64) return hexToBytes(value);
  }

  try {
    const raw = localStorage.getItem(FALLBACK_STORAGE_KEY);
    if (raw && raw.length === 64) return hexToBytes(raw);
  } catch {
    // Ignore storage errors in restricted contexts.
  }

  return null;
}

async function writeStoredSecret(secret: Uint8Array): Promise<void> {
  const db = await openDb();
  if (db) {
    await new Promise<void>(resolve => {
      try {
        const tx = db.transaction(STORE_NAME, "readwrite");
        tx.objectStore(STORE_NAME).put(secret, KEY_ID);
        tx.oncomplete = () => resolve();
        tx.onerror = () => resolve();
      } catch {
        resolve();
      }
    });
    db.close();
  }

  try {
    localStorage.setItem(FALLBACK_STORAGE_KEY, bytesToHex(secret));
  } catch {
    // Ignore storage errors in restricted contexts.
  }
}

async function loadOrCreate(): Promise<DeviceIdentity> {
  let secret = await readStoredSecret();
  if (!secret) {
    secret = ed.utils.randomSecretKey();
    await writeStoredSecret(secret);
  }
  const publicBytes = ed.getPublicKey(secret);
  return {
    secret,
    publicBytes,
    publicHex: bytesToHex(publicBytes),
  };
}

export function getIdentity(): Promise<DeviceIdentity> {
  cached ??= loadOrCreate();
  return cached;
}

export async function resetIdentity(): Promise<DeviceIdentity> {
  const secret = ed.utils.randomSecretKey();
  await writeStoredSecret(secret);
  const publicBytes = ed.getPublicKey(secret);
  const next: DeviceIdentity = {
    secret,
    publicBytes,
    publicHex: bytesToHex(publicBytes),
  };
  cached = Promise.resolve(next);
  return next;
}

/// Builds `thingy_proto::http::session_message(server, key, at)` and signs it.
export async function signSessionStart(
  identity: DeviceIdentity,
  serverHex: string,
  atSeconds: number,
): Promise<{ key: string; at: number; signature: Uint8Array }> {
  const serverBytes = hexToBytes(serverHex);
  if (serverBytes.length !== 32) {
    throw new Error("server id must be 32 bytes");
  }

  const msg = new Uint8Array(SESSION_CONTEXT.length + 32 + 32 + 8);
  msg.set(SESSION_CONTEXT, 0);
  msg.set(serverBytes, SESSION_CONTEXT.length);
  msg.set(identity.publicBytes, SESSION_CONTEXT.length + 32);

  const view = new DataView(msg.buffer, SESSION_CONTEXT.length + 64, 8);
  view.setBigUint64(0, BigInt(atSeconds), false);

  const signature = ed.sign(msg, identity.secret);
  return {
    key: identity.publicHex,
    at: atSeconds,
    signature,
  };
}

/// Builds `thingy_proto::link::message(server, device, signed_at, name)` and signs it.
export function signLinkOfferBytes(
  identity: DeviceIdentity,
  serverHex: string,
  name: string,
  signedAtSeconds: number,
): Uint8Array {
  const serverBytes = hexToBytes(serverHex);
  if (serverBytes.length !== 32) {
    throw new Error("server id must be 32 bytes");
  }
  const nameBytes = new TextEncoder().encode(name);
  const msg = new Uint8Array(LINK_CONTEXT.length + 32 + 32 + 8 + nameBytes.length);
  msg.set(LINK_CONTEXT, 0);
  msg.set(serverBytes, LINK_CONTEXT.length);
  msg.set(identity.publicBytes, LINK_CONTEXT.length + 32);
  const view = new DataView(msg.buffer, LINK_CONTEXT.length + 64, 8);
  view.setBigUint64(0, BigInt(signedAtSeconds), false);
  msg.set(nameBytes, LINK_CONTEXT.length + 72);
  return ed.sign(msg, identity.secret);
}
