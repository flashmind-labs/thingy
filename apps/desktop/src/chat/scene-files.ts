// The model files a `3d` block shows. Its frame has no network, so the app reads each file and
// hands it over. The desktop, the web app and the phone share this.
import { z } from "zod";

export type SceneFile = { id: string; bytes: ArrayBuffer } | { id: string; error: string };

/// What the hosts answer for a file the server no longer keeps: the desktop and web, then the phone.
const GONE: readonly unknown[] = ["No longer available", "not found"];

const part = z.object({ type: z.string().catch(""), file: z.string().nullable().catch(null), children: z.array(z.unknown()).catch([]) });
const scene = z.object({ objects: z.array(z.unknown()) });

/// The files a block's models name, each once, those in groups included.
export function sceneFileIds(source: string): string[] {
  let json: unknown;
  try { json = JSON.parse(source); } catch { return []; }
  const found = new Set<string>();

  const visit = (objects: unknown[]) => {
    for (const object of objects) {
      const read = part.safeParse(object);
      if (!read.success) continue;
      const { type, file, children } = read.data;
      if (type.trim().toLowerCase() === "model" && file !== null) found.add(file);
      visit(children);
    }
  };
  const read = scene.safeParse(json);
  if (read.success) visit(read.data.objects);
  return [...found];
}

/// The files scenes on the page show, so a larger view of one reads nothing again.
const kept = new Map<string, { bytes: Promise<ArrayBuffer>; scenes: number }>();

/// A plain loop, since `Uint8Array.from` with a callback takes seconds for a large model.
function decode(data: string): ArrayBuffer {
  const text = atob(data), bytes = new Uint8Array(text.length);
  for (let at = 0; at < text.length; at++) bytes[at] = text.charCodeAt(at);
  return bytes.buffer;
}

function take(id: string, read: (id: string) => Promise<string>) {
  const known = kept.get(id);
  if (known) { known.scenes++; return known; }

  const entry = { bytes: read(id).then(decode), scenes: 1 };
  kept.set(id, entry);
  entry.bytes.catch(() => { if (kept.get(id) === entry) kept.delete(id); });
  return entry;
}

function reason(error: unknown): string {
  if (GONE.includes(error)) return "This model is no longer available.";
  // The phone's own limit.
  if (typeof error === "string" && error.includes("too large")) return "This model is too large to show here. Open the chat on a computer.";
  return "Could not load this model.";
}

/// Gives `send` each file `source` names, reading as base64 those not kept yet. Call what it
/// returns when the scene goes: it gets nothing more, and files no other scene shows are dropped.
export function loadSceneFiles(source: string, read: (id: string) => Promise<string>, send: (file: SceneFile) => void): () => void {
  let live = true;
  const taken = sceneFileIds(source).map(id => ({ id, entry: take(id, read) }));

  for (const { id, entry } of taken) {
    entry.bytes.then(bytes => { if (live) send({ id, bytes }); }, (error: unknown) => {
      console.warn("loading a scene's model:", error);
      if (live) send({ id, error: reason(error) });
    });
  }

  return () => {
    if (!live) return;
    live = false;
    for (const { id, entry } of taken) if (--entry.scenes === 0 && kept.get(id) === entry) kept.delete(id);
  };
}
