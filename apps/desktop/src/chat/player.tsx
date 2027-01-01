// Sound and video a chat carries, played in place. The file downloads when
// it is first played, so a chat costs nothing to look at.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { fileKind, fileSize } from "./file-label.ts";
import { playsAlone } from "../share/held-media.ts";
import { GONE, saveSentFile, type SentFile } from "./media.ts";
import { extensionOf } from "./panel-state.ts";
import { Since } from "./turn-heading-view.tsx";
import { aspectOf, videoFacts, type VideoCard, type VideoInfo } from "./video-state.ts";

/// Types for files that came without one.
const TYPES: Record<string, string> = {
  mp3: "audio/mpeg", m4a: "audio/mp4", aac: "audio/aac", wav: "audio/wav", flac: "audio/flac", ogg: "audio/ogg", oga: "audio/ogg", opus: "audio/ogg",
  mp4: "video/mp4", m4v: "video/mp4", webm: "video/webm", mov: "video/quicktime",
};
const typeOf = (file: SentFile) => /^(audio|video)\//.test(file.mime) ? file.mime : TYPES[extensionOf(file)] ?? "";

type Media = { kind: "idle" } | { kind: "loading" } | { kind: "ready"; url: string } | { kind: "failed"; message: string };

/// The one that plays; another that starts stops it.
let playing: HTMLMediaElement | null = null;
function started(element: HTMLMediaElement) {
  if (playing !== element) playing?.pause();
  playing = element;
}

/// The file's bytes as an address to play, once `load` asked for them. A `held` one plays only when
/// it names no part elsewhere.
function useMedia(file: SentFile, held: boolean): { media: Media; load(): void; broken(): void } {
  const [media, setMedia] = useState<Media>({ kind: "idle" });
  const made = useRef<{ url: string | null; gone: boolean }>({ url: null, gone: false });
  useEffect(() => {
    made.current.gone = false;
    return () => {
      made.current.gone = true;
      if (made.current.url) URL.revokeObjectURL(made.current.url);
      made.current.url = null;
    };
  }, [file.id]);

  const load = () => {
    if (media.kind === "loading" || media.kind === "ready") return;
    setMedia({ kind: "loading" });
    invoke<string>("file_data", { id: file.id, name: file.name, mime: file.mime || null }).then(data => {
      if (made.current.gone) return;
      const bytes = Uint8Array.from(atob(data), char => char.charCodeAt(0));
      if (held && !playsAlone(bytes)) return setMedia({ kind: "failed", message: "This can load parts from elsewhere, so it does not play here. You can save it to Downloads." });
      const url = URL.createObjectURL(new Blob([bytes], { type: typeOf(file) }));
      made.current.url = url;
      setMedia({ kind: "ready", url });
    }).catch(error => { if (!made.current.gone) setMedia({ kind: "failed", message: String(error) === GONE ? GONE : "Could not load it. Tap to try again." }); });
  };
  return { media, load, broken: () => setMedia({ kind: "failed", message: "This cannot play here." }) };
}

/// `m:ss` for a time in seconds.
export const clock = (seconds: number) => {
  const whole = Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds)) : 0;
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
};

const Glyph = ({ children }: { children: ReactNode }) => <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">{children}</svg>;
const PLAY = <Glyph><path d="M8 5v14l11-7z" /></Glyph>, PAUSE = <Glyph><path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" /></Glyph>;

/// A sound: play and pause, its place in time, and Save unless it is the user's own recording.
export function AudioPlayer({ file, held, name = file.name, saves = true }: { file: SentFile; held: boolean; name?: string; saves?: boolean }) {
  const { media, load, broken } = useMedia(file, held);
  const audio = useRef<HTMLAudioElement>(null);
  const [on, setOn] = useState(false), [at, setAt] = useState(0), [length, setLength] = useState(0);
  const about = media.kind === "failed" ? media.message : media.kind === "ready" ? `${clock(at)} / ${clock(length)}` : [fileKind(file), fileSize(file.size)].filter(Boolean).join(", ");
  const press = () => {
    const element = audio.current;
    if (!element) return load();
    if (element.paused) void element.play().catch(() => {});
    else element.pause();
  };

  return <div className={`dplayer${media.kind === "failed" && media.message === GONE ? " gone" : ""}`} role="group" aria-label={name}>
    <button type="button" className="go" aria-label={on ? `Pause ${name}` : `Play ${name}`} disabled={media.kind === "loading" || (media.kind === "failed" && media.message === GONE)} onClick={press}>{media.kind === "loading" ? <span className="dspin" /> : on ? PAUSE : PLAY}</button>
    <div className="col"><span className="nm">{name}</span>
      {media.kind === "ready" && <input type="range" className="dseek" aria-label={`Time in ${name}`} aria-valuetext={clock(at)} min={0} max={length || 0} step="any" value={Math.min(at, length)} onChange={event => { const to = Number(event.currentTarget.value); setAt(to); if (audio.current) audio.current.currentTime = to; }} />}
      <span className="sz" role={media.kind === "failed" ? "alert" : undefined}>{about}</span></div>
    {saves && <button type="button" className="dfsave" aria-label={`Save ${file.name}`} title="Save to Downloads" onClick={() => void saveSentFile(file)}><Icon name="save" /></button>}
    {media.kind === "ready" && <audio ref={audio} src={media.url} autoPlay onPlay={event => { started(event.currentTarget); setOn(true); }} onPause={() => setOn(false)} onEnded={() => { setOn(false); setAt(0); }}
      onTimeUpdate={event => setAt(event.currentTarget.currentTime)} onDurationChange={event => { const end = event.currentTarget.duration; setLength(Number.isFinite(end) ? end : 0); }} onError={broken} />}
  </div>;
}

/// A video: a card until it is played, then the video itself. `preload` shows the first frame of
/// one just made; `info` is what its call asked for and got, `null` for any other video.
export function VideoPlayer({ file, held, info = null, preload = false }: { file: SentFile; held: boolean; info?: VideoInfo | null; preload?: boolean }) {
  const { media, load, broken } = useMedia(file, held);
  const [pressed, setPressed] = useState(false);
  const [read, setRead] = useState<{ picture: string; seconds: number | null } | null>(null);
  useEffect(() => { if (preload && !held) load(); }, []);
  const facts = info ? videoFacts(info, read?.picture ?? null, read?.seconds ?? null) : [];
  const about = (media.kind === "failed" ? [media.message, ...facts] : [...facts, fileKind(file), fileSize(file.size)]).filter(Boolean).join(info ? " · " : ", ");
  const gone = media.kind === "failed" && media.message === GONE;
  const save = <button type="button" className="dfsave" aria-label={`Save ${file.name}`} title="Save to Downloads" onClick={() => void saveSentFile(file)}><Icon name="save" /></button>;
  const measure = ({ videoWidth, videoHeight, duration }: HTMLVideoElement) => {
    if (videoWidth && videoHeight) setRead({ picture: `${videoWidth}×${videoHeight}`, seconds: Number.isFinite(duration) ? duration : null });
  };

  return <div className={`dplayer video${gone ? " gone" : ""}`} role="group" aria-label={file.name}>
    {media.kind === "ready"
      ? <video src={pressed ? media.url : `${media.url}#t=0.001`} controls autoPlay={pressed} preload="metadata" playsInline controlsList="nodownload noremoteplayback" disablePictureInPicture aria-label={file.name} onLoadedMetadata={event => measure(event.currentTarget)} onPlay={event => started(event.currentTarget)} onError={broken} />
      : <button type="button" className="poster" style={info ? { aspectRatio: aspectOf(info.aspect) } : undefined} aria-label={`Play ${file.name}`} disabled={media.kind === "loading" || gone} onClick={() => { setPressed(true); load(); }}>{media.kind === "loading" ? <span className="dspin" /> : <span className="go">{PLAY}</span>}</button>}
    <div className="col"><span className="nm">{file.name}</span><span className="sz" role={media.kind === "failed" ? "alert" : undefined}>{about}</span></div>
    {save}
    {info?.prompt && <VideoPrompt prompt={info.prompt} />}
  </div>;
}

const VideoPrompt = ({ prompt }: { prompt: string }) => <details><summary>Prompt</summary><p>{prompt}</p></details>;

/// A video that is being made, in its shape, or why it was not.
export function PendingVideo({ card: { info, state } }: { card: VideoCard }) {
  const name = info.name ?? "Video";
  return <div className="dplayer video pending" role="group" aria-label={name}>
    {state.kind === "making"
      ? <div className="poster making" role="status" style={{ aspectRatio: aspectOf(info.aspect) }}><span>Making your video</span>{state.since !== null && <Since start={state.since} />}</div>
      : <div className="failed" role="alert">{state.reason}</div>}
    <div className="col"><span className="nm">{name}</span><span className="sz">{videoFacts(info).join(" · ")}</span></div>
    {info.prompt && <VideoPrompt prompt={info.prompt} />}
  </div>;
}
