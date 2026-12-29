// Addresses in text that can be another person's, and the words on the place of a picture that
// loads only when pressed.

/// The most of an address after its host that shows.
const SHOWN_PATH = 60;

/// `address` when it is a web page's, else `null`. It is read as the page would: on the web, one
/// without a scheme or a host is a page of the server's.
export function webUrl(address: string | null): URL | null {
  if (!address?.trim()) return null;

  try {
    const url = new URL(address, document.baseURI);
    return url.protocol === "https:" || url.protocol === "http:" ? url : null;
  } catch {
    return null;
  }
}

/// The host of a mail address, as the browser would resolve it.
function mailHost(host: string): string {
  try { return new URL(`https://${host}`).host; } catch { return host; }
}

/// Where a link goes, to read. `whole` when nothing of the address is missing from `text`.
export interface Address { text: string; whole: boolean }

/// Where `url` goes: its host as the browser resolves it, always all of it, then its path, cut when
/// long. A user name before the host, which can look like another host, stays out. A mail address
/// shows whole, as anything in it can name who gets the mail.
export function shownAddress(url: URL): Address {
  if (url.protocol === "mailto:") return { text: `${url.pathname.replace(/@([^@,]*)/g, (_, host: string) => `@${mailHost(host)}`)}${url.search}`, whole: true };
  const path = `${url.pathname === "/" ? "" : url.pathname}${url.search}${url.hash}`, cut = path.length > SHOWN_PATH;
  return { text: `${url.host}${cut ? `${path.slice(0, SHOWN_PATH)}…` : path}`, whole: !cut && !url.username && !url.password };
}

/// The most of a picture's description on its place, as it is another's text and stands beside the host.
const SHOWN_ALT = 80;

/// The words on the place of a held picture, whose description is `alt`: its address first. `rest`
/// is the whole address when it is longer than what shows, to show before anything loads. `does` says
/// what a press does.
export interface Held { alt: string; address: string; label: string; rest: string | null }
export function heldPicture(address: string, alt: string, does = "Load picture"): Held | null {
  const url = webUrl(address);
  if (!url) return null;
  const words = alt.trim() || "Picture", said = words.length > SHOWN_ALT ? `${words.slice(0, SHOWN_ALT)}\u2026` : words, { text, whole } = shownAddress(url);
  return { alt: said, address: text, label: `${does}: ${text}, ${said}`, rest: whole ? null : url.href };
}
