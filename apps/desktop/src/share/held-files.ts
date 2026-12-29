// Files of turns that can repeat a chat another person shared. Such a file stays held wherever it
// opens later, as another chat can show it too, so this device keeps which ones they are.

const KEPT = "thingy.heldFiles";
/// Those this window drew, should they not be kept.
const drawn = new Set<string>();

/// The chat that holds each file, by the file's ID.
function kept(): Record<string, string> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEPT) ?? "{}");
    if (typeof saved !== "object" || saved === null) return {};
    return Object.fromEntries(Object.entries(saved).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
  } catch {
    return {};
  }
}

export const isHeldFile = (id: string) => drawn.has(id) || Object.hasOwn(kept(), id);

/// Keeps whether a turn of `chat`, `null` before it has an ID, holds file `id`. Only that chat can
/// let it go, as when the app had to hold it before it knew.
export function noteFile(id: string, chat: string | null, held: boolean) {
  if (held) drawn.add(id);
  if (chat === null) return;
  const files = kept();
  if (held ? Object.hasOwn(files, id) : files[id] !== chat) return;
  if (held) files[id] = chat;
  else { delete files[id]; drawn.delete(id); }

  try { localStorage.setItem(KEPT, JSON.stringify(files)); } catch (error) { console.warn("keeping a held file:", error); }
}
