// What a turn sent besides its text: files, pictures and product cards.
import { memo, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CornerDownRight, Download, FileText } from "lucide-react";
import { z } from "zod";
import { fileKind, fileSize } from "../desktop/src/chat/file-label.ts";
import { Products } from "./cards";
import { PictureViewer } from "./media";
import type { Asset, Step } from "./threads";

const GONE = "No longer available";
const file = z.object({
  id: z.string(),
  name: z.string(),
  mime: z.string(),
  size: z.number(),
});
const web = z.url({ protocol: /^https$/ });
/// What `steps.rs` keeps of a result that sent something.
const sent = z.object({
  file: file.nullish(),
  images: z.array(
    z.object({
      url: web.nullish().catch(null),
      file: file.nullish(),
      caption: z.string(),
    }),
  ),
});
const SENDERS = new Set([
  "send_file",
  "attach_file",
  "send_image",
  "image_gen",
  "video_gen",
  "audio_gen",
  "3d_gen",
]);

/// Meshy's tools for 3D models, whose results can hold a file.
const MESHY = /_3d$|^meshy_/;

export function sentBy(step: Step) {
  if (!step.success || step.pending || !(SENDERS.has(step.name) || MESHY.test(step.name))) return null;
  try {
    return sent.safeParse(JSON.parse(step.output)).data ?? null;
  } catch {
    return null;
  }
}

/// A file's row: a tap opens it, and the button saves it to Downloads.
export function FileCard({ file }: { file: Asset }) {
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const about = [fileKind(file), file.size ? fileSize(file.size) : ""]
    .filter(Boolean)
    .join(", ");
  async function run(command: "open_file" | "save_file") {
    if (busy) return;
    setBusy(true);
    setNote("Downloading…");
    try {
      await invoke(command, { id: file.id, name: file.name, mime: file.mime });
      setNote(command === "save_file" ? "Saved to Downloads" : "");
    } catch (error) {
      setNote(String(error));
    } finally {
      setBusy(false);
    }
  }
  const gone = note === GONE;
  return (
    <span className="dfilerow">
      <button
        className={"dfile" + (gone ? " gone" : "")}
        disabled={gone}
        onClick={() => void run("open_file")}
      >
        <span className="ic">
          <FileText size={18} />
        </span>
        <span className="dcol">
          <span className="nm">{file.name}</span>
          <span className="sz" role="status">
            {note || about}
          </span>
        </span>
        {busy && <span className="dspin" />}
      </button>
      {!gone && (
        <button
          className="dfsave"
          aria-label={"Save " + file.name}
          disabled={busy}
          onClick={() => void run("save_file")}
        >
          <Download size={18} />
        </button>
      )}
    </span>
  );
}

/// Pictures kept on the server, once read, as data addresses.
const read = new Map<string, Promise<string>>();
function kept(file: Asset) {
  const known = read.get(file.id);
  if (known) return known;

  const reading = invoke<string>("file_data", { id: file.id }).then(
    (data) => `data:${file.mime};base64,${data}`,
  );
  read.set(file.id, reading);
  reading.catch(() => read.delete(file.id));
  return reading;
}

/// A picture of the chat, kept on the server or on the web.
export function SentPicture({
  file,
  url,
  caption,
}: {
  file: Asset | null;
  url: string | null;
  caption: string;
}) {
  const [src, setSrc] = useState(url);
  const [gone, setGone] = useState(false);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!file) return;
    let active = true;
    kept(file).then(
      (data) => active && setSrc(data),
      () => active && setGone(true),
    );
    return () => {
      active = false;
    };
  }, [file?.id]);
  const title = caption || file?.name || "Picture";
  if (gone) return <span className="drpic gone">Picture not available</span>;
  return (
    <span className="drpic">
      <button className="pic" aria-label={title} onClick={() => setOpen(true)}>
        {src && <img alt="" src={src} onError={() => setGone(true)} />}
      </button>
      {open && src && (
        <PictureViewer
          src={src}
          title={title}
          link={url}
          file={file}
          close={() => setOpen(false)}
        />
      )}
    </span>
  );
}

/// The files and pictures a prompt carried.
export function Assets({ assets, mine }: { assets: Asset[]; mine: boolean }) {
  if (!assets.length) return null;
  const pictures = assets.filter((a) => a.mime.startsWith("image/"));
  const files = assets.filter((a) => !a.mime.startsWith("image/"));
  return (
    <div className={"sent" + (mine ? " mine" : "")}>
      {pictures.length > 0 && (
        <div className="drpics">
          {pictures.map((a) => (
            <SentPicture key={a.id} file={a} url={null} caption="" />
          ))}
        </div>
      )}
      {files.map((a) => (
        <FileCard key={a.id} file={a} />
      ))}
    </div>
  );
}

export const SentResults = memo(function SentResults({
  steps,
}: {
  steps: Step[];
}) {
  const results = steps.flatMap((step) => {
    const result = sentBy(step);
    return result ? [{ id: step.call_id, ...result }] : [];
  });
  const products = steps.filter((s) => s.success && s.name === "show_products");
  if (!results.length && !products.length) return null;
  return (
    <div className="sent">
      {products.map((s) => (
        <Products group key={s.call_id} source={s.output} />
      ))}
      {results.map((r) =>
        r.images.length ? (
          <div className="drpics" key={r.id}>
            {r.images.map((image, i) => (
              <SentPicture
                key={i}
                file={image.file ?? null}
                url={image.url ?? null}
                caption={image.caption}
              />
            ))}
          </div>
        ) : (
          r.file && <FileCard key={r.id} file={r.file} />
        ),
      )}
    </div>
  );
});

const suggested = z.object({ replies: z.array(z.string()) });
/// The follow-ups a turn suggests, as rows that send them.
export function Replies({
  steps,
  send,
}: {
  steps: Step[];
  send: (text: string) => void;
}) {
  const step = steps.findLast((s) => s.name === "suggest_replies" && s.success);
  if (!step) return null;
  let replies: string[];
  try {
    replies = suggested.parse(JSON.parse(step.output)).replies;
  } catch {
    return null;
  }
  return (
    <div className="dreplies">
      {replies.slice(0, 4).map((reply) => (
        <button key={reply} onClick={() => send(reply)}>
          <CornerDownRight size={15} aria-hidden="true" />
          {reply}
        </button>
      ))}
    </div>
  );
}
