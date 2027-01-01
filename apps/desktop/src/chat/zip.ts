// Dependency-free PKZIP (STORE method 0) builder, reader, CRC-32, and filename deduplicator.

export interface ZipInputEntry {
  readonly name: string;
  readonly data: Uint8Array;
}

export interface ExtractedZipEntry {
  readonly name: string;
  readonly data: Uint8Array<ArrayBuffer>;
  readonly crc32: number;
}

const LOCAL_FILE_HEADER_SIG = 0x04034b50;
const CENTRAL_DIR_HEADER_SIG = 0x02014b50;
const EOCD_SIG = 0x06054b50;
const UTF8_NAME_FLAG = 0x0800;
const DOS_TIME = 0;
const DOS_DATE = ((2026 - 1980) << 9) | (1 << 5) | 1;

const CRC32_TABLE: Uint32Array = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let crc = i;
    for (let bit = 0; bit < 8; bit++) {
      crc = (crc & 1) !== 0 ? (0xedb88320 ^ (crc >>> 1)) : (crc >>> 1);
    }
    table[i] = crc >>> 0;
  }
  return table;
})();

/// Computes the unsigned 32-bit IEEE 802.3 CRC-32 checksum of `data`.
export function computeCrc32(data: Uint8Array): number {
  let crc = 0xffffffff;
  for (let i = 0; i < data.length; i++) {
    crc = CRC32_TABLE[(crc ^ data[i]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

/// Strips directory traversal segments, leading dots, and control characters from a filename.
export function sanitizeZipEntryName(raw: string): string {
  const leaf = raw.split(/[/\\]/).pop() ?? "";
  const cleaned = leaf.replace(/[\x00-\x1f]/g, "").replace(/^\.+/, "").trim();
  return cleaned || "file";
}

/// Ensures `name` has an image file extension matching `mime` when `name` lacks one.
export function ensurePictureExtension(name: string, mime: string): string {
  const clean = sanitizeZipEntryName(name);
  const dot = clean.lastIndexOf(".");
  if (dot > 0 && dot < clean.length - 1 && !clean.slice(dot + 1).includes(" ")) {
    return clean;
  }
  const sub = mime.toLowerCase().startsWith("image/") ? mime.slice(6).toLowerCase() : "png";
  const ext = sub === "jpeg" ? "jpg" : sub === "svg+xml" ? "svg" : (sub || "png");
  return `${clean}.${ext}`;
}

/// Ensures an archive filename ends with `.zip`.
export function normalizeZipArchiveName(raw: string): string {
  const clean = sanitizeZipEntryName(raw || "photos.zip");
  return /\.zip$/i.test(clean) ? clean : `${clean}.zip`;
}

/// Deduplicates colliding filenames by numbering colliding entries (`01-name.jpg`, `02-name.jpg`)
/// while leaving unique filenames unchanged.
export function deduplicateZipNames(names: readonly string[]): string[] {
  const cleaned = names.map(sanitizeZipEntryName);
  const counts = new Map<string, number>();
  for (const name of cleaned) {
    const key = name.toLowerCase();
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }

  const used = new Set<string>();
  const nextSeq = new Map<string, number>();
  const out: string[] = [];

  for (const name of cleaned) {
    const key = name.toLowerCase();
    if ((counts.get(key) ?? 0) === 1 && !used.has(key)) {
      used.add(key);
      out.push(name);
      continue;
    }

    let seq = nextSeq.get(key) ?? 0;
    while (true) {
      seq += 1;
      const prefix = seq < 10 ? `0${seq}` : String(seq);
      const candidate = `${prefix}-${name}`;
      const candKey = candidate.toLowerCase();
      if (!used.has(candKey)) {
        nextSeq.set(key, seq);
        used.add(candKey);
        out.push(candidate);
        break;
      }
    }
  }

  return out;
}

/// Decodes a `data:<mime>;base64,...` URL into raw bytes and MIME type, or `null` if invalid.
export function dataUrlToBytes(dataUrl: string): { readonly mime: string; readonly bytes: Uint8Array<ArrayBuffer> } | null {
  if (!dataUrl.startsWith("data:")) return null;
  const sep = dataUrl.indexOf(";base64,");
  if (sep <= 5) return null;
  const mime = dataUrl.slice(5, sep);
  const b64 = dataUrl.slice(sep + 8);
  try {
    const binary = atob(b64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    return { mime, bytes };
  } catch {
    return null;
  }
}

/// Builds a standard PKZIP archive (STORE method 0) from `entries`, deduplicating colliding names.
export function buildZipArchive(entries: readonly ZipInputEntry[]): Uint8Array<ArrayBuffer> {
  if (entries.length > 0xffff) {
    throw new RangeError(`ZIP archive supports up to 65535 entries (got ${entries.length}).`);
  }

  const encoder = new TextEncoder();
  const uniqueNames = deduplicateZipNames(entries.map(entry => entry.name));
  const prepared = entries.map((entry, idx) => {
    const nameBytes = encoder.encode(uniqueNames[idx]);
    if (nameBytes.length > 0xffff) {
      throw new RangeError("ZIP entry filename exceeds 65535 bytes.");
    }
    return {
      nameBytes,
      data: entry.data,
      crc: computeCrc32(entry.data),
    };
  });

  let localTotal = 0;
  let centralTotal = 0;
  for (const item of prepared) {
    localTotal += 30 + item.nameBytes.length + item.data.length;
    centralTotal += 46 + item.nameBytes.length;
  }
  const totalBytes = localTotal + centralTotal + 22;
  if (totalBytes > 0xffffffff) {
    throw new RangeError("ZIP archive exceeds 4 GiB PKZIP limit.");
  }

  const out = new Uint8Array(totalBytes);
  const view = new DataView(out.buffer);
  let localOffset = 0;
  let centralOffset = localTotal;

  for (const item of prepared) {
    const entryLocalStart = localOffset;
    const size = item.data.length;
    const nameLen = item.nameBytes.length;

    // Local file header (30 bytes)
    view.setUint32(localOffset, LOCAL_FILE_HEADER_SIG, true);
    view.setUint16(localOffset + 4, 20, true);
    view.setUint16(localOffset + 6, UTF8_NAME_FLAG, true);
    view.setUint16(localOffset + 8, 0, true);
    view.setUint16(localOffset + 10, DOS_TIME, true);
    view.setUint16(localOffset + 12, DOS_DATE, true);
    view.setUint32(localOffset + 14, item.crc, true);
    view.setUint32(localOffset + 18, size, true);
    view.setUint32(localOffset + 22, size, true);
    view.setUint16(localOffset + 26, nameLen, true);
    view.setUint16(localOffset + 28, 0, true);
    out.set(item.nameBytes, localOffset + 30);
    out.set(item.data, localOffset + 30 + nameLen);
    localOffset += 30 + nameLen + size;

    // Central directory file header (46 bytes)
    view.setUint32(centralOffset, CENTRAL_DIR_HEADER_SIG, true);
    view.setUint16(centralOffset + 4, 20, true);
    view.setUint16(centralOffset + 6, 20, true);
    view.setUint16(centralOffset + 8, UTF8_NAME_FLAG, true);
    view.setUint16(centralOffset + 10, 0, true);
    view.setUint16(centralOffset + 12, DOS_TIME, true);
    view.setUint16(centralOffset + 14, DOS_DATE, true);
    view.setUint32(centralOffset + 16, item.crc, true);
    view.setUint32(centralOffset + 20, size, true);
    view.setUint32(centralOffset + 24, size, true);
    view.setUint16(centralOffset + 28, nameLen, true);
    view.setUint16(centralOffset + 30, 0, true);
    view.setUint16(centralOffset + 32, 0, true);
    view.setUint16(centralOffset + 34, 0, true);
    view.setUint16(centralOffset + 36, 0, true);
    view.setUint32(centralOffset + 38, 0, true);
    view.setUint32(centralOffset + 42, entryLocalStart, true);
    out.set(item.nameBytes, centralOffset + 46);
    centralOffset += 46 + nameLen;
  }

  // End of central directory record (22 bytes)
  const eocdOffset = localTotal + centralTotal;
  view.setUint32(eocdOffset, EOCD_SIG, true);
  view.setUint16(eocdOffset + 4, 0, true);
  view.setUint16(eocdOffset + 6, 0, true);
  view.setUint16(eocdOffset + 8, prepared.length, true);
  view.setUint16(eocdOffset + 10, prepared.length, true);
  view.setUint32(eocdOffset + 12, centralTotal, true);
  view.setUint32(eocdOffset + 16, localTotal, true);
  view.setUint16(eocdOffset + 20, 0, true);

  return out;
}

/// Reads and validates a STORE (method 0) PKZIP archive, verifying headers and CRC-32 checksums.
export function readZipArchive(archive: Uint8Array): ExtractedZipEntry[] {
  if (archive.byteLength < 22) {
    throw new Error("ZIP archive is shorter than 22-byte EOCD record.");
  }
  const view = new DataView(archive.buffer, archive.byteOffset, archive.byteLength);
  const decoder = new TextDecoder();

  let eocdOffset = -1;
  const minEocd = Math.max(0, archive.byteLength - 22 - 0xffff);
  for (let pos = archive.byteLength - 22; pos >= minEocd; pos--) {
    if (view.getUint32(pos, true) === EOCD_SIG) {
      eocdOffset = pos;
      break;
    }
  }
  if (eocdOffset < 0) {
    throw new Error("Missing PKZIP End of Central Directory signature.");
  }

  const totalEntries = view.getUint16(eocdOffset + 10, true);
  const cdSize = view.getUint32(eocdOffset + 12, true);
  const cdOffset = view.getUint32(eocdOffset + 16, true);
  if (cdOffset + cdSize > eocdOffset) {
    throw new Error("PKZIP Central Directory bounds exceed EOCD offset.");
  }

  const entries: ExtractedZipEntry[] = [];
  let cursor = cdOffset;
  for (let i = 0; i < totalEntries; i++) {
    if (cursor + 46 > eocdOffset || view.getUint32(cursor, true) !== CENTRAL_DIR_HEADER_SIG) {
      throw new Error(`Invalid Central Directory header at entry ${i}.`);
    }
    const method = view.getUint16(cursor + 10, true);
    if (method !== 0) {
      throw new Error(`Unsupported ZIP compression method ${method} (expected STORE 0).`);
    }
    const expectedCrc = view.getUint32(cursor + 16, true);
    const compSize = view.getUint32(cursor + 20, true);
    const uncompSize = view.getUint32(cursor + 24, true);
    const nameLen = view.getUint16(cursor + 28, true);
    const extraLen = view.getUint16(cursor + 30, true);
    const commentLen = view.getUint16(cursor + 32, true);
    const localOffset = view.getUint32(cursor + 42, true);

    const name = decoder.decode(archive.subarray(cursor + 46, cursor + 46 + nameLen));
    cursor += 46 + nameLen + extraLen + commentLen;

    if (localOffset + 30 > cdOffset || view.getUint32(localOffset, true) !== LOCAL_FILE_HEADER_SIG) {
      throw new Error(`Invalid Local File Header for "${name}".`);
    }
    const localNameLen = view.getUint16(localOffset + 26, true);
    const localExtraLen = view.getUint16(localOffset + 28, true);
    const dataStart = localOffset + 30 + localNameLen + localExtraLen;
    if (compSize !== uncompSize || dataStart + uncompSize > cdOffset) {
      throw new Error(`Invalid payload bounds for "${name}".`);
    }
    const data = new Uint8Array(uncompSize);
    data.set(archive.subarray(dataStart, dataStart + uncompSize));
    const actualCrc = computeCrc32(data);
    if (actualCrc !== expectedCrc) {
      throw new Error(`CRC-32 mismatch for "${name}": expected ${expectedCrc}, got ${actualCrc}.`);
    }
    entries.push({ name, data, crc32: actualCrc });
  }

  return entries;
}
