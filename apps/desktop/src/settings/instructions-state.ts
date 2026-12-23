// The user's instructions (GetCustomInstructions): sizes and what Save may
// send, as pure functions.

/// The longest instructions the server takes, in bytes of UTF-8.
export const MAX_BYTES = 16 * 1024;

export function bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

/// "Markdown · 0.4 of 16 KB".
export function sizeLabel(text: string): string {
  return `Markdown · ${(bytes(text) / 1024).toFixed(1)} of ${MAX_BYTES / 1024} KB`;
}

/// Whether Save has something to send: a change the server would take. The
/// server trims what it keeps.
export function canSave(draft: string, saved: string): boolean {
  return draft.trim() !== saved && bytes(draft.trim()) <= MAX_BYTES;
}
