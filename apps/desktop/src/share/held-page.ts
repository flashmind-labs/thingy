// A web page that Thingy wrote where it can hold another person's text, as a document for a frame
// that runs no scripts (`sandbox=""`). Scripts have ways out that no policy closes in every web
// view, such as WebRTC.
import DOMPurify from "dompurify";

/// Only what the page carries itself. It is the first thing in the document, and a policy that the
/// page adds can only take more away.
const POLICY = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; media-src data:; form-action 'none'; base-uri 'none'";

/// The parts of a drawing that name another part of it.
const DRAWN_FROM = new Set(["lineargradient", "radialgradient", "pattern", "filter", "textpath"]);

/// What a policy does not cover goes with the markup: refreshes and links that take the frame
/// elsewhere, and hints that look up a host. A link within the page goes too, as the frame reads it
/// against the app's own address. An instance of its own, so its hook is for pages only.
const purifier = DOMPurify();
purifier.addHook("afterSanitizeAttributes", element => {
  // Any element can be a link in SVG and MathML.
  const name = element.localName.toLowerCase();

  for (const attribute of ["href", "xlink:href"]) {
    const address = element.getAttribute(attribute) ?? "";
    if ((DRAWN_FROM.has(name) && address.startsWith("#")) || (name === "image" && address.startsWith("data:image/"))) continue;
    element.removeAttribute(attribute);
  }
});

/// `html` as such a document.
export function heldPage(html: string): string {
  const safe = purifier.sanitize(html, { WHOLE_DOCUMENT: true, FORBID_TAGS: ["form"] });
  return `<!doctype html><meta http-equiv="Content-Security-Policy" content="${POLICY}">${safe}`;
}
