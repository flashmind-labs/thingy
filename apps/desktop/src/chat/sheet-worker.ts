// Reads a sheet file away from the window, which stays usable while a large
// one opens, and hands out its rows as the grid scrolls to them.
import { openWorkbook, type OpenedWorkbook } from "./sheet-reader.ts";
import type { SheetReply, SheetRequest } from "./sheet-state.ts";

let book: OpenedWorkbook | null = null;
const reply = (message: SheetReply) => postMessage(message);

addEventListener("message", (event: MessageEvent<SheetRequest>) => {
  const request = event.data;

  switch (request.kind) {
    case "open":
      try {
        book = openWorkbook(request.bytes, request.extension);
        reply({ kind: "opened", sheets: book.sheets });
      } catch (error) {
        console.warn("opening a sheet:", error);
        const locked = error instanceof Error && /password|encrypt/i.test(error.message);
        reply({ kind: "failed", message: locked ? "This file has a password. Open it in another app." : "Could not read this file. Try opening it in another app." });
      }
      return;
    case "rows":
      reply({ kind: "rows", sheet: request.sheet, block: request.block, rows: book?.rows(request.sheet, request.block) ?? [] });
  }
});
