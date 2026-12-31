// What an HTML dashboard's page and the app say to each other. The page runs scripts nobody
// here wrote, so everything it sends is checked before use.

/// The skin's colors and fonts, which a page reads as `--thingy-<name>`.
export const THEME_TOKENS = ["ink", "surface", "elev", "border", "fg", "muted", "accent", "on-accent", "link", "ok", "warn", "err", "body", "mono"] as const;

export interface PageTheme {
  dark: boolean;
  tokens: Record<string, string>;
}

/// What a page asks of the app.
export type PageRequest =
  /// The result of the query it declared as `name`.
  | { kind: "thingy-data"; call: number; name: string }
  /// Public JSON, read by the server for an API that refuses browsers.
  | { kind: "thingy-json"; call: number; url: string }
  /// A web link, in the browser.
  | { kind: "thingy-open"; url: string }
  /// The colors to draw in.
  | { kind: "thingy-ready" };

export type PageAnswer =
  | { kind: "thingy-answer"; call: number; ok: true; json: string }
  | { kind: "thingy-answer"; call: number; ok: false; error: string }
  | { kind: "thingy-theme"; theme: PageTheme };

/// The request in `message`, or null for anything else a page posts.
export function pageRequest(message: unknown): PageRequest | null {
  if (typeof message !== "object" || message === null || !("kind" in message)) return null;
  const call = "call" in message && typeof message.call === "number" ? message.call : null;
  const url = "url" in message && typeof message.url === "string" ? message.url : null;

  switch (message.kind) {
    case "thingy-ready":
      return { kind: "thingy-ready" };
    case "thingy-data":
      return call !== null && "name" in message && typeof message.name === "string" ? { kind: "thingy-data", call, name: message.name } : null;
    case "thingy-json":
      return call !== null && url !== null ? { kind: "thingy-json", call, url } : null;
    case "thingy-open":
      return url !== null && /^https?:\/\//i.test(url) ? { kind: "thingy-open", url } : null;
    default:
      return null;
  }
}

/// Reads Thingy's live theme tokens from the document root for a sandboxed page frame.
export function readPageTheme(): PageTheme {
  const style = getComputedStyle(document.documentElement);
  const tokens = Object.fromEntries(THEME_TOKENS.map(name => [name, style.getPropertyValue(`--${name}`).trim()]));
  return { dark: style.colorScheme === "dark", tokens };
}

/// Whether the user just clicked in `frame`. A webview before Safari 16.4 only tells that the
/// frame has the focus.
export function frameClicked(frame: HTMLIFrameElement): boolean {
  return "userActivation" in navigator ? navigator.userActivation.isActive : document.activeElement === frame;
}
