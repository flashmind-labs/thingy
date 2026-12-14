// The assistants table: who asked for one, for which app key, and how far
// the host got with it.

/// The part of D1 this uses, so tests can run it on SQLite.
export interface Db {
  prepare(sql: string): Statement;
}

export interface Statement {
  bind(...values: (string | number | null)[]): Statement;
  first(): Promise<Record<string, unknown> | null>;
  all(): Promise<{ results: Record<string, unknown>[] }>;
  run(): Promise<unknown>;
}

/// `pending`: asked for, the host has not started it. `ready`: running at
/// `address`. `failed`: the host could not start it. `removing`: its owner
/// deleted it and the host has not cleaned up yet.
export type Assistant = { id: string; email: string; ownerKey: string } & (
  | { state: "pending" }
  | { state: "ready"; address: string }
  | { state: "failed"; error: string }
  | { state: "removing" }
);

/// An iroh public key, as the app shows it: 32 bytes of hex.
const KEY = /^[0-9a-f]{64}$/;
const ID = /^[0-9a-f]{16}$/;
const ADDRESS = /^iroh:[0-9a-f]{64}$/;
const MAX_ERROR = 300;

export function appKey(text: unknown): string | null {
  const key = typeof text === "string" ? text.trim().toLowerCase() : "";
  return KEY.test(key) ? key : null;
}

export function assistantId(text: unknown): string | null {
  return typeof text === "string" && ID.test(text) ? text : null;
}

export function address(text: unknown): string | null {
  return typeof text === "string" && ADDRESS.test(text) ? text : null;
}

function assistant(row: Record<string, unknown>): Assistant | null {
  const { id, email, owner_key: ownerKey, state } = row;
  if (typeof id !== "string" || typeof email !== "string" || typeof ownerKey !== "string") return null;

  const base = { id, email, ownerKey };
  if (state === "pending" || state === "removing") return { ...base, state };

  if (state === "ready") {
    const at = address(row.address);
    return at ? { ...base, state, address: at } : null;
  }

  if (state === "failed") return { ...base, state, error: typeof row.error === "string" ? row.error : "" };

  return null;
}

export async function find(db: Db, email: string): Promise<Assistant | null> {
  const row = await db.prepare("SELECT * FROM assistants WHERE email = ?").bind(email).first();
  return row ? assistant(row) : null;
}

/// Asks for an assistant for `email`. False when the email has one already
/// or the server is full.
export async function create(db: Db, email: string, ownerKey: string, limit: number, now: number): Promise<boolean> {
  const id = [...crypto.getRandomValues(new Uint8Array(8))].map(byte => byte.toString(16).padStart(2, "0")).join("");
  await db
    .prepare("INSERT INTO assistants (id, email, owner_key, state, created, updated) SELECT ?, ?, ?, 'pending', ?, ? WHERE (SELECT COUNT(*) FROM assistants) < ? ON CONFLICT (email) DO NOTHING")
    .bind(id, email, ownerKey, now, now, limit)
    .run();

  return (await find(db, email))?.id === id;
}

/// Tries a failed assistant again.
export async function retry(db: Db, email: string, now: number): Promise<void> {
  await db.prepare("UPDATE assistants SET state = 'pending', error = NULL, updated = ? WHERE email = ? AND state = 'failed'").bind(now, email).run();
}

/// Marks `email`'s assistant for the host to stop and erase.
export async function remove(db: Db, email: string, now: number): Promise<void> {
  await db.prepare("UPDATE assistants SET state = 'removing', address = NULL, error = NULL, updated = ? WHERE email = ?").bind(now, email).run();
}

/// What the host has to do: assistants to start and assistants to erase.
export interface Work {
  start: { id: string; owner: string }[];
  remove: { id: string }[];
}

export async function work(db: Db): Promise<Work> {
  const { results } = await db.prepare("SELECT * FROM assistants WHERE state IN ('pending', 'removing') ORDER BY created").all();
  const found = results.map(assistant).filter(row => row !== null);

  return {
    start: found.filter(row => row.state === "pending").map(row => ({ id: row.id, owner: row.ownerKey })),
    remove: found.filter(row => row.state === "removing").map(row => ({ id: row.id })),
  };
}

/// What the host says it did with an assistant.
export type Report = { id: string } & ({ result: "ready"; address: string } | { result: "failed"; error: string } | { result: "removed" });

export function report(body: unknown): Report | null {
  if (typeof body !== "object" || body === null || !("id" in body) || !("result" in body)) return null;

  const id = assistantId(body.id);
  if (!id) return null;

  if (body.result === "removed") return { id, result: "removed" };

  if (body.result === "ready" && "address" in body) {
    const at = address(body.address);
    return at ? { id, result: "ready", address: at } : null;
  }

  if (body.result === "failed" && "error" in body && typeof body.error === "string") return { id, result: "failed", error: body.error.slice(0, MAX_ERROR) };

  return null;
}

/// Records a report. Each one only moves an assistant out of the state the
/// work was handed out in, so a late report cannot undo a delete.
export async function record(db: Db, said: Report, now: number): Promise<void> {
  if (said.result === "removed") {
    await db.prepare("DELETE FROM assistants WHERE id = ? AND state = 'removing'").bind(said.id).run();
  } else if (said.result === "ready") {
    await db.prepare("UPDATE assistants SET state = 'ready', address = ?, error = NULL, updated = ? WHERE id = ? AND state = 'pending'").bind(said.address, now, said.id).run();
  } else {
    await db.prepare("UPDATE assistants SET state = 'failed', error = ?, updated = ? WHERE id = ? AND state = 'pending'").bind(said.error, now, said.id).run();
  }
}
