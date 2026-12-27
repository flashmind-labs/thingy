export const WINDOWS = typeof navigator !== "undefined" && navigator.userAgent.includes("Windows");
export const MOBILE = typeof navigator !== "undefined" && /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
/// Whether the system draws the window's title bar, light or dark: on Windows and Linux.
export const OWN_TITLE_BAR = typeof navigator !== "undefined" && !MOBILE && !/Mac/.test(navigator.userAgent);

/// Whether Return sends what is typed. On a phone it adds a line, and the
/// Send button sends.
export const RETURN_SENDS = !MOBILE;

/// The app modifier: Control on Windows, Command on macOS.
export function commandKey(e: { metaKey: boolean; ctrlKey?: boolean }, windows = WINDOWS): boolean {
  return windows ? !!e.ctrlKey : e.metaKey;
}
