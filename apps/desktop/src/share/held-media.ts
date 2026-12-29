// Whether a sound or video that can hold another person's text plays from its own bytes alone. A
// playlist names its parts by address, and a QuickTime or MP4 file can too.

const text = (bytes: Uint8Array, at: number) => String.fromCharCode(...bytes.subarray(at, at + 4));

/// The boxes of an MP4 from `start` to `end`: each one's name and where its contents are.
function* boxesOf(bytes: Uint8Array, start: number, end: number): Generator<{ name: string; start: number; end: number }> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);

  for (let at = start; at + 8 <= end;) {
    const short = view.getUint32(at), long = short === 1 && at + 16 <= end, head = long ? 16 : 8;
    const size = long ? Number(view.getBigUint64(at + 8)) : short === 0 ? end - at : short;
    if (size < head || at + size > end) throw new Error("a broken box");
    yield { name: text(bytes, at + 4), start: at + head, end: at + size };
    at += size;
  }
}

/// The boxes on the way to `dref`, which says where a track's data is.
const HOLDERS = new Set(["moov", "trak", "mdia", "minf", "dinf"]);
/// A movie that names others, and one whose boxes are packed out of sight.
const ELSEWHERE = new Set(["rmra", "cmov"]);

function ownBoxes(bytes: Uint8Array, start: number, end: number): boolean {
  for (const box of boxesOf(bytes, start, end)) {
    if (ELSEWHERE.has(box.name)) return false;
    if (HOLDERS.has(box.name) && !ownBoxes(bytes, box.start, box.end)) return false;
    // After a version and a count, each entry with its last flag set is the file itself.
    if (box.name === "dref") for (const entry of boxesOf(bytes, box.start + 8, box.end)) if (entry.end - entry.start < 4 || !(bytes[entry.start + 3] & 1)) return false;
  }
  return true;
}

/// Whether `bytes` are of a kind that carries all of its parts.
export function playsAlone(bytes: Uint8Array): boolean {
  const first = text(bytes, 0);
  if (["RIFF", "OggS", "fLaC", "\x1a\x45\xdf\xa3"].includes(first) || first.startsWith("ID3")) return true;
  // The frames of MP3 and AAC. 0xff 0xfe begins a text.
  if (bytes[0] === 0xff && bytes[1] >= 0xe0 && bytes[1] < 0xfe) return true;
  if (!["ftyp", "moov", "mdat", "wide", "free", "skip"].includes(text(bytes, 4))) return false;
  try { return ownBoxes(bytes, 0, bytes.length); } catch { return false; }
}
