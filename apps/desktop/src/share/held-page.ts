// A web page that Thingy wrote where it can hold another person's text, as a document for a frame
// that runs no scripts (`sandbox=""`). Scripts have ways out that no policy closes in every web
// view, such as WebRTC.
import DOMPurify from "dompurify";

/// Only what the page carries itself. It is the first thing in the document, and a policy that the
/// page adds can only take more away.
const POLICY = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; media-src data:; form-action 'none'; base-uri 'none'";

/// What a policy does not cover goes with the markup: refreshes and links that take the frame
/// elsewhere, and hints that look up a host. An instance of its own, so its hook is for pages only.
const purifier = DOMPurify();
purifier.addHook("afterSanitizeAttributes", element => {
  // Any element can be a link in SVG and MathML. A drawing's own picture is none.
  for (const name of ["href", "xlink:href"]) {
    const address = element.getAttribute(name);
    if (address === null || address.startsWith("#") || (element.localName === "image" && address.startsWith("data:image/"))) continue;
    element.removeAttribute(name);
  }
});

/// `html` as such a document.
export function heldPage(html: string): string {
  const safe = purifier.sanitize(html, { WHOLE_DOCUMENT: true, FORBID_TAGS: ["form"] });
  return `<!doctype html><meta http-equiv="Content-Security-Policy" content="${POLICY}">${safe}`;
}
