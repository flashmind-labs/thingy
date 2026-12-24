import { useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Download, ExternalLink, X } from "lucide-react";
import { usePinchZoom } from "../desktop/src/chat/pinch-zoom.ts";
import { invoke } from "@tauri-apps/api/core";
import { useBackHandler } from "./back";
import type { Attachment, Asset } from "./threads";

export async function attachments(input: File[], existing: Attachment[]) {
  const files = [...existing];
  for (const file of input) {
    if (file.size > 5 * 1024 * 1024) throw Error("Choose files up to 5 MB.");
    const data = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () =>
        typeof reader.result === "string"
          ? resolve(reader.result)
          : reject(Error("Cannot read attachment"));
      reader.onerror = () => reject(Error("Cannot read attachment"));
      reader.readAsDataURL(file);
    });
    files.push({
      name: file.name,
      mime: file.type || "application/octet-stream",
      data,
    });
  }
  if (
    files.filter((f) => f.mime.startsWith("image/")).length > 8 ||
    files.reduce((sum, f) => sum + f.data.length, 0) > 7 * 1024 * 1024
  )
    throw Error("Attach up to eight images and 5 MB total.");
  return files;
}

/// A sent picture has no name of its own; Downloads needs one with its type.
function named(name: string, mime: string) {
  if (name.includes(".")) return name;
  return name + "." + mime.replace("image/", "").replace("jpeg", "jpg");
}

/// A picture over the whole app: two fingers zoom it, and Back, Close or a
/// tap beside it leaves. `link` is its address on the web.
export function PictureViewer({
  src,
  title,
  link,
  file = null,
  close,
}: {
  src: string;
  title: string;
  link: string | null;
  file?: Asset | null;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useBackHandler(true, close);
  const image = usePinchZoom();
  const [note, setNote] = useState("");
  function save(kept: Asset) {
    const { id, name, mime } = kept;
    invoke("save_file", { id, name: named(name, mime), mime }).then(
      () => setNote("Saved to Downloads"),
      (error) => setNote(String(error)),
    );
  }
  useLayoutEffect(() => {
    dialog.current?.showModal();
  }, []);
  return createPortal(
    <dialog
      ref={dialog}
      className="picture-viewer"
      aria-label={title}
      onClose={close}
      // React passes a portal's taps on to the message around it.
      onClick={(event) => event.stopPropagation()}
    >
      <header>
        <b role="status">{note || title}</b>
        {file && (
          <button aria-label="Save picture" onClick={() => save(file)}>
            <Download size={20} />
          </button>
        )}
        {link && (
          <button
            aria-label="Open in browser"
            onClick={() => void openUrl(link).catch(() => {})}
          >
            <ExternalLink size={20} />
          </button>
        )}
        <button aria-label="Close" onClick={() => dialog.current?.close()}>
          <X size={22} />
        </button>
      </header>
      <div
        onClick={(event) => {
          if (event.target === event.currentTarget) dialog.current?.close();
        }}
      >
        <img ref={image} src={src} alt={title} />
      </div>
    </dialog>,
    document.body,
  );
}

// The server's Transcribe stream accepts mono signed 16-bit PCM at 16 kHz.
export async function transcribe(recording: Blob) {
  const ctx = new OfflineAudioContext(1, 1, 16000);
  const audio = await ctx.decodeAudioData(await recording.arrayBuffer());
  if (audio.duration > 60) throw Error("Record up to one minute.");
  const samples = new DataView(new ArrayBuffer(audio.length * 2));
  const left = audio.getChannelData(0),
    right = audio.numberOfChannels > 1 ? audio.getChannelData(1) : left;
  for (let i = 0; i < left.length; i++)
    samples.setInt16(
      i * 2,
      Math.max(
        -32768,
        Math.min(32767, Math.round((left[i] + right[i]) * 16384)),
      ),
      true,
    );
  const bytes = new Uint8Array(samples.buffer);
  let data = "";
  for (let i = 0; i < bytes.length; i += 8192)
    data += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return invoke<string>("dictate", { audio: btoa(data) });
}
