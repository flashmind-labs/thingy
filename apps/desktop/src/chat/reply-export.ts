// A finished reply taken out of the chat: as Markdown, or printed to PDF.
import { contentMarkdown } from "./copy-markdown.ts";
import { saveCodeText } from "./media.ts";
import { openMenuBy } from "../ui/menu.ts";
import { MOBILE } from "../ui/platform.ts";

const replyTexts = (turn: Element) => turn.querySelectorAll<HTMLElement>(":scope > .dcoderen.agent > .dreplytext");

export function replyMarkdown(turn: Element | null): string {
  return turn ? Array.from(replyTexts(turn), contentMarkdown).filter(Boolean).join("\n\n") : "";
}

/// Opens the print sheet with this reply alone, where it can be saved as a PDF. The marks only
/// matter to the print styles, and the sheet gives no reliable end, so the next print clears them.
async function printReply(turn: Element) {
  for (const marked of document.querySelectorAll("[data-print]")) marked.removeAttribute("data-print");

  for (const text of replyTexts(turn)) {
    text.setAttribute("data-print", "reply");
    for (let above = text.parentElement; above && above !== document.documentElement; above = above.parentElement) above.setAttribute("data-print", "path");
  }

  // A picture in a closed tab or a folded section has not been fetched yet.
  const pictures = Array.from(replyTexts(turn), text => [...text.querySelectorAll("img")]).flat();
  await Promise.allSettled(pictures.map(picture => {
    picture.loading = "eager";
    return picture.decode();
  }));

  window.print();
}

export function openSaveReply(by: HTMLElement) {
  const turn = by.closest(".turn");
  if (!turn) return;

  const markdown = { label: "Markdown", on: () => void saveCodeText("Thingy reply.md", replyMarkdown(turn)) };
  // The phone's webview has no print command.
  openMenuBy(by, "Save reply", MOBILE ? [markdown] : [markdown, { label: "PDF", on: () => void printReply(turn) }]);
}
