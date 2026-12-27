// The + in the prompt: a photo taken now, pictures and files from the device, or a drawing made here.
import { createElement } from "react";
import { MAX_IMAGES, PIC_SIDE, attach, attachPicture, attachedCount, attachError } from "./attach.ts";
import { focusAsk } from "./chat.ts";
import { drawingPicture } from "./draw-paint.ts";
import { drawing, forgetDrawing, redo, undo } from "./draw-state.ts";
import { DrawPage } from "./draw-view.tsx";
import { openPhotos, PHOTO_GRID } from "./photo-sheet.tsx";
import { openPanel } from "./panel.ts";
import { Icon } from "../ui/icons.tsx";
import { openMenuBy, type MenuItem } from "../ui/menu.ts";
import { openSheet } from "../ui/parts.ts";
import { commandKey, MOBILE } from "../ui/platform.ts";

/// `send` sends the prompt as it stands, with what is attached.
export function AttachButton({ send }: { send(): void }) {
  const items: MenuItem[] = [
    // The Android app's Photos starts with the camera.
    ...MOBILE && !PHOTO_GRID ? [{ label: "Camera", on: () => pickFiles("camera") }] : [],
    ...MOBILE ? [{ label: "Photos", on: pickPhotos }] : [],
    { label: MOBILE ? "Files" : "Files…", on: () => pickFiles("files") },
    { label: "Draw", on: () => openDrawing(send) },
    ...MOBILE ? [] : [{ label: "Thingy's browser", on: () => { openPanel({ kind: "browser", quiet: false }); } }],
  ];
  return <button type="button" className="dattach" aria-label="Attach" title="Attach files or draw" aria-haspopup="menu" onClick={event => openMenuBy(event.currentTarget, "Attach", items)}><Icon name="plus" size={18} /></button>;
}

function pickPhotos() {
  const system = () => pickFiles("photos");
  if (PHOTO_GRID) openPhotos(system);
  else system();
}

let picker: HTMLInputElement | null = null;

/// Opens the system's picker for pictures or any files, or the camera for one photo.
function pickFiles(from: "camera" | "photos" | "files") {
  picker?.remove();
  // In the page while it is open: a web view may drop one nothing holds.
  const input = picker = document.createElement("input");
  Object.assign(input, { type: "file", multiple: from !== "camera", accept: from === "files" ? "" : "image/*", hidden: true });
  if (from === "camera") input.setAttribute("capture", "environment");
  const done = () => { input.remove(); if (picker === input) picker = null; };
  input.addEventListener("cancel", done);
  input.addEventListener("change", () => {
    const files = [...input.files ?? []];
    done();
    void attach(files).then(() => { if (!MOBILE) focusAsk(); });
  });
  document.body.append(input);
  input.click();
}

function openDrawing(send: () => void) {
  /// Puts the drawing in the message; false when it cannot carry one more.
  const add = () => {
    const picture = drawingPicture(drawing.getState().strokes, PIC_SIDE);
    if (!picture) return false;
    sheet.close();
    if (attachedCount() >= MAX_IMAGES) { attachError(`Up to ${MAX_IMAGES} attachments in one message`); return false; }
    attachPicture(picture);
    forgetDrawing();
    return true;
  };
  const addAndSend = () => { if (add()) send(); };
  const sheet = openSheet("Draw", "dw-sheet", {
    scrim: "dw-scrim",
    onKey: event => {
      if (!commandKey(event)) return;
      const key = event.key.toLowerCase();
      if (key === "z") { if (event.shiftKey) redo(); else undo(); }
      else if (key === "enter") addAndSend();
      else return;
      event.preventDefault();
      event.stopImmediatePropagation();
    },
  });
  sheet.render(createElement(DrawPage, { close: sheet.close, add: () => { add(); }, send: addAndSend }));
}
