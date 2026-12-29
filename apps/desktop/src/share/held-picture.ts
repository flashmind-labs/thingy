// Addresses in text that can be another person's, and the words on the place of a picture that
// loads only when pressed.

/// The most of an address that shows; the host comes first, so it always does.
const SHOWN_ADDRESS = 60;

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

/// Where `url` goes, to read: its host, then its path. A user name before the host, which can
/// look like another host, stays out.
export function shownAddress(url: URL): string {
  const text = `${url.host}${url.pathname === "/" ? "" : url.pathname}${url.search}`;
  return text.length > SHOWN_ADDRESS ? `${text.slice(0, SHOWN_ADDRESS)}…` : text;
}

/// The words on the place of a held picture, whose description is `alt`.
export function heldPicture(address: string, alt: string): { alt: string; address: string; label: string } | null {
  const url = webUrl(address);
  if (!url) return null;
  const said = alt.trim() || "Picture", place = shownAddress(url);
  return { alt: said, address: place, label: `Load picture: ${said}, ${place}` };
}
