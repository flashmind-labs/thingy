// Every keyboard shortcut of the app, by where it works. The Keyboard shortcuts
// sheet (⌘/ and Settings) draws this list and nothing else does.

/// What a row needs to be shown: the Thingy server or live mode. Rows whose feature is off are
/// left out.
export type Needs = "server" | "live";

/// One shortcut: its key caps ("/" between alternatives, a space between keys
/// pressed in turn) and what it does.
export interface Shortcut {
  keys: string;
  does: string;
  needs?: Needs | readonly Needs[];
}

export interface ShortcutSection {
  title: string;
  /// What every row of the section needs, besides its own.
  needs?: Needs;
  rows: readonly Shortcut[];
}

/// What is on: the server rows show when `server` and the live rows when `live`.
export interface Features {
  server: boolean;
  live: boolean;
}

export const SHORTCUTS: readonly ShortcutSection[] = [
  { title: "Anywhere", rows: [
    { keys: "⌥ ⌥", does: "Open Thingy" },
    { keys: "⌘1-9", does: "Go to one of the nine latest chats, listed while the key is held", needs: "server" },
    { keys: "double click", does: "Start live mode, on the avatar", needs: "live" },
  ] },
  { title: "Quick bar", rows: [
    { keys: "⌘O", does: "Open Thingy" },
    { keys: "⇧⌘M", does: "Pick the model", needs: "server" },
  ] },
  { title: "General", rows: [
    { keys: "⌘= ⌘-", does: "Zoom in, out" },
    { keys: "⌘0", does: "Actual size" },
  ] },
  { title: "Window", rows: [
    { keys: "⌘K", does: "Search" },
    { keys: "⌘B", does: "Notifications" },
    { keys: "⌘,", does: "Settings" },
    { keys: "⌘/", does: "Keyboard shortcuts" },
    { keys: "⌘N", does: "New chat", needs: "server" },
    { keys: "⇧⌘N", does: "New window" },
    { keys: "⌃tab", does: "Next chat in the sidebar", needs: "server" },
    { keys: "⌃⇧tab", does: "Previous chat in the sidebar", needs: "server" },
    { keys: "⌘[", does: "Back" },
    { keys: "⌘]", does: "Forward" },
    { keys: "⌘W", does: "Close the window" },
    { keys: "⇧⌘W", does: "Archive the open chat", needs: "server" },
    { keys: "⌘M", does: "Memories", needs: "server" },
    { keys: "⇧⌘M", does: "Pick the model", needs: "server" },
    { keys: "⌘J", does: "Routines", needs: "server" },
    { keys: "⌘L", does: "Skills", needs: "server" },
  ] },
  { title: "Selected text in a chat", needs: "server", rows: [
    { keys: "Q", does: "Quote it in your message" },
    { keys: "H", does: "Highlight it, or remove the highlight" },
  ] },
  { title: "Find in chat", rows: [
    { keys: "⌘F", does: "Find in the conversation" },
    { keys: "⌘G / ⇧⌘G", does: "Next or previous match, while searching" },
    { keys: "↩", does: "Next match, in the search field" },
    { keys: "⇧↩", does: "Previous match, in the search field" },
    { keys: "esc", does: "Close search" },
  ] },
  { title: "Search", rows: [
    { keys: "↑ ↓", does: "Move" },
    { keys: "↩", does: "Open" },
    { keys: "tab", does: "Back to the input" },
    { keys: "⌘↩", does: "Ask Thingy", needs: "server" },
    { keys: "esc", does: "Close" },
  ] },
  { title: "Lists", rows: [
    { keys: "↑ ↓", does: "Move", needs: "server" },
    { keys: "tab", does: "Actions", needs: "server" },
    { keys: "⌘R", does: "Rename", needs: "server" },
    { keys: "⌘P", does: "Pin", needs: "server" },
    { keys: "⌘E", does: "Archive or restore a chat", needs: "server" },
    { keys: "⌘⌫", does: "Delete or forget", needs: "server" },
  ] },
  { title: "Sheets and menus", rows: [
    { keys: "esc", does: "Close" },
    { keys: "↑ ↓", does: "Move in a menu" },
    { keys: "⌘↩", does: "Confirm a sheet" },
  ] },
];

/// The sections whose features are on; a section left with no rows goes.
export function visibleShortcuts(on: Features, sections: readonly ShortcutSection[] = SHORTCUTS): ShortcutSection[] {
  return sections
    .filter(s => !s.needs || on[s.needs])
    .map(s => ({ title: s.title, rows: s.rows.filter(r => [r.needs ?? []].flat().every(need => on[need])) }))
    .filter(s => s.rows.length);
}

/// Case and spaces ignored: "⌘k" finds ⌘K.
const squash = (s: string) => s.toLowerCase().replace(/\s+/g, "");

/// The rows that match what was typed in the filter, in their sections: by a word of
/// what they do, by their keys, or all of a section whose title matches.
export function filterShortcuts(sections: readonly ShortcutSection[], query: string): ShortcutSection[] {
  const q = squash(query);
  if (!q) return [...sections];
  const out: ShortcutSection[] = [];

  for (const s of sections) {
    if (squash(s.title).includes(q)) { out.push(s); continue; }
    const rows = s.rows.filter(r => squash(r.does).includes(q) || squash(r.keys).includes(q));
    if (rows.length) out.push({ title: s.title, rows });
  }

  return out;
}
