import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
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

export function Preview({ file }: { file: Asset }) {
  const [data, show] = useState(""),
    [error, fail] = useState("");
  const image = /^image\/(png|jpeg|webp|gif)$/.test(file.mime);
  const text =
    file.mime.startsWith("text/") || file.mime === "application/json";
  async function load() {
    if (data) {
      show("");
      return;
    }
    try {
      const raw = await invoke<string>("file_data", { id: file.id });
      if (image) show("data:" + file.mime + ";base64," + raw);
      else
        show(
          new TextDecoder().decode(
            Uint8Array.from(atob(raw), (c) => c.charCodeAt(0)),
          ),
        );
    } catch (e) {
      fail(String(e));
    }
  }
  return (
    <div>
      {image || text ? (
        <button className="dbtn" onClick={() => void load()}>
          {data ? "Close" : "Preview"} {file.name}
        </button>
      ) : (
        <small>
          {file.name} · {file.mime}
        </small>
      )}
      {data &&
        (image ? (
          <img className="preview" alt={file.name} src={data} />
        ) : (
          <pre>{data}</pre>
        ))}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

// The server's Transcribe stream accepts mono signed 16-bit PCM at 16 kHz.
export async function transcribe(file: File) {
  if (file.size > 12 * 1024 * 1024)
    throw Error("Choose a recording up to one minute.");
  const ctx = new OfflineAudioContext(1, 1, 16000);
  const audio = await ctx.decodeAudioData(await file.arrayBuffer());
  if (audio.duration > 60) throw Error("Choose a recording up to one minute.");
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
