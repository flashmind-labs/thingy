// The phone's Photos: a live camera first, then its own pictures, newest first.
// A tap opens one over the whole screen, to look at closely or to take a photo.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { MAX_IMAGES, PIC_SIDE, attached, attachedCount, attachPicture, attachError, canvasJpeg } from "./attach.ts";
import { openPanel } from "./panel.ts";
import { usePinchZoom } from "./pinch-zoom.ts";
import { pinchStep, type Touches } from "./viewer-state.ts";
import { pushLayer } from "../ui/escape.ts";
import { Icon } from "../ui/icons.tsx";
import { openSheet, useDialogRef } from "../ui/parts.ts";
import { MOBILE } from "../ui/platform.ts";
import { invoke, IS_TAURI } from "../ui/tauri.ts";

/// Only the Android app can list the phone's pictures; elsewhere the system's picker does.
export const PHOTO_GRID = IS_TAURI && MOBILE && /Android/i.test(navigator.userAgent);

interface Photo { id: number; added: number }
type PhotoPage = { access: "allowed"; photos: Photo[]; more: boolean } | { access: "none" };
type Camera = { state: "starting" } | { state: "on"; stream: MediaStream } | { state: "off" };
/// What fills the screen, and the tile it grew from.
type Open = { kind: "camera"; from: DOMRect } | { kind: "photo"; photo: Photo; from: DOMRect };

const TILE_SIDE = 320;
const VIEW_SIDE = 2048;
const ZOOM_MOST = 5;

const readPhoto = (photo: Photo, side: number) => invoke<string>("phone_photo", { id: photo.id, side });

/// `pickOthers` opens the system's picker, which has every album.
export function openPhotos(pickOthers: () => void) {
  const sheet = openSheet("Photos", "ph-sheet", { scrim: "ph-scrim" });
  sheet.render(<PhotoSheet close={sheet.close} pickOthers={() => { sheet.close(); pickOthers(); }} />);
}

function PhotoSheet({ close, pickOthers }: { close(): void; pickOthers(): void }) {
  const [photos, setPhotos] = useState<Photo[]>([]);
  const [listing, setListing] = useState<"loading" | "more" | "all" | "none">("loading");
  const [picked, setPicked] = useState<Photo[]>([]);
  const [open, setOpen] = useState<Open | null>(null);
  const [adding, setAdding] = useState(false);
  const mounted = useRef(true);
  // Android drops a second permission question asked over the first.
  const camera = useCamera(listing !== "loading" || photos.length > 0);
  const room = MAX_IMAGES - attachedCount();

  const load = useCallback(async (after: Photo | null) => {
    setListing("loading");
    try {
      const page = await invoke<PhotoPage>("phone_photos", { after });
      if (!mounted.current) return;
      if (page.access === "none") { setListing("none"); return; }
      setPhotos(before => after ? [...before, ...page.photos] : page.photos);
      setListing(page.more ? "more" : "all");
    } catch { if (mounted.current) setListing(after ? "all" : "none"); }
  }, []);
  useEffect(() => { mounted.current = true; void load(null); return () => { mounted.current = false; }; }, [load]);

  const toggle = (photo: Photo) => setPicked(before => before.some(one => one.id === photo.id) ? before.filter(one => one.id !== photo.id) : before.length < room ? [...before, photo] : before);

  const add = async (chosen: Photo[]) => {
    if (adding) return;
    if (chosen.length > room) { close(); attachError(`Up to ${MAX_IMAGES} attachments in one message`); return; }
    setAdding(true);
    const read = await Promise.allSettled(chosen.map(photo => readPhoto(photo, PIC_SIDE)));
    if (!mounted.current) return;
    close();
    for (const picture of read) if (picture.status === "fulfilled") attachPicture(picture.value);
    if (read.some(picture => picture.status === "rejected")) attachError("A picture could not be read");
  };
  const take = (picture: string) => {
    close();
    if (room < 1) attachError(`Up to ${MAX_IMAGES} attachments in one message`);
    else attachPicture(picture);
  };
  const editOne = async (photo: Photo) => {
    if (adding) return;
    if (room < 1) { close(); attachError(`Up to ${MAX_IMAGES} attachments in one message`); return; }
    setAdding(true);
    try {
      const url = await readPhoto(photo, PIC_SIDE);
      if (!mounted.current) return;
      close();
      if (!attachPicture(url)) return;
      openPanel({ kind: "pictures", pictures: [{ url, name: "Attached image" }], at: 0, editing: true, attachedAt: attached.pics.length - 1 });
    } catch {
      if (!mounted.current) return;
      close();
      attachError("A picture could not be read");
    }
  };

  return <>
    <header className="dw-head">
      <button type="button" className="dw-act" aria-label="Close" title="Close" onClick={close}><Icon name="cross" /></button>
      <b>Photos</b>
      <button type="button" className="dbtn" onClick={pickOthers}>Albums</button>
    </header>
    <div className="ph-grid">
      <button type="button" className="ph-tile ph-camera" aria-label="Take a photo" disabled={camera.state !== "on"} onClick={event => setOpen({ kind: "camera", from: event.currentTarget.getBoundingClientRect() })}>
        {camera.state === "on" && <Live stream={camera.stream} />}
        <CameraIcon />
      </button>
      {photos.map(photo => {
        const at = picked.findIndex(one => one.id === photo.id);
        return <div key={photo.id} className="ph-tile" data-picked={at !== -1 || undefined}>
          <button type="button" className="ph-open" aria-label="Open picture" onClick={event => setOpen({ kind: "photo", photo, from: event.currentTarget.getBoundingClientRect() })}><Thumb photo={photo} /></button>
          <PickMark at={at} pick={() => toggle(photo)} />
        </div>;
      })}
      {listing === "more" && <More key={photos.length} load={() => void load(photos.at(-1) ?? null)} />}
      {listing === "none" && <p className="ph-note">To see your pictures here, allow photos for Thingy in the phone's settings. Albums works without it.</p>}
      {listing === "all" && photos.length === 0 && <p className="ph-note">No pictures yet</p>}
    </div>
    {picked.length > 0 && <footer className="dw-foot"><button type="button" className="dbtn pri" disabled={adding} onClick={() => void add(picked)}>{picked.length === 1 ? "Add 1 picture" : `Add ${picked.length} pictures`}</button></footer>}
    {open?.kind === "camera" && <Full label="Camera" from={open.from} back={() => setOpen(null)}>
      {camera.state === "on" ? <Viewfinder stream={camera.stream} take={take} /> : <p className="ph-note">{camera.state === "off" ? "The camera is not available" : ""}</p>}
    </Full>}
    {open?.kind === "photo" && <Full label="Picture" from={open.from} back={() => setOpen(null)}
      mark={<PickMark at={picked.findIndex(one => one.id === open.photo.id)} pick={() => toggle(open.photo)} />}>
      <Closer photo={open.photo} />
      <footer className="dw-foot">
        {picked.length === 0 && <button type="button" className="dbtn" disabled={adding} onClick={() => void editOne(open.photo)}>Edit</button>}
        <button type="button" className="dbtn pri" disabled={adding} onClick={() => void add(picked.some(one => one.id === open.photo.id) ? picked : [...picked, open.photo])}>Add to message</button>
      </footer>
    </Full>}
  </>;
}

const openCamera = (id: string | null) => navigator.mediaDevices.getUserMedia({ video: { ...(id === null ? { facingMode: { ideal: "environment" } } : { deviceId: { exact: id } }), width: { ideal: 1920 }, height: { ideal: 1440 } } });

/// The main back camera, null while the web view does not name the cameras. Android gives it the
/// lowest number, as in "camera2 0, facing back", but the web view prefers the highest, which
/// can be the ultra-wide one.
async function mainCamera(): Promise<string | null> {
  const back = (await navigator.mediaDevices.enumerateDevices()).flatMap(({ deviceId, label }) => {
    const number = /^camera2? (\d+), facing back/.exec(label)?.[1];
    return number === undefined ? [] : [{ deviceId, number: Number(number) }];
  });
  back.sort((one, other) => one.number - other.number);
  return back[0]?.deviceId ?? null;
}

/// The back camera's picture while `wanted` and the app is in front.
function useCamera(wanted: boolean): Camera {
  const [camera, setCamera] = useState<Camera>({ state: "starting" });
  const [front, setFront] = useState(!document.hidden);

  useEffect(() => {
    const change = () => setFront(!document.hidden);
    document.addEventListener("visibilitychange", change);
    return () => document.removeEventListener("visibilitychange", change);
  }, []);

  useEffect(() => {
    if (!wanted || !front) return;
    let active = true;
    let stream: MediaStream | null = null;
    const stop = () => stream?.getTracks().forEach(track => track.stop());

    void (async () => {
      try {
        const known = await mainCamera();
        if (!active) return;
        stream = await openCamera(known);

        // The first time, the cameras have names only once one is open.
        const main = known ?? await mainCamera();
        if (active && main !== null && stream.getVideoTracks()[0]?.getSettings().deviceId !== main) {
          stop();
          stream = await openCamera(main);
        }

        if (active) setCamera({ state: "on", stream });
        else stop();
      } catch { if (active) setCamera({ state: "off" }); }
    })();
    return () => { active = false; stop(); setCamera({ state: "starting" }); };
  }, [wanted, front]);

  return camera;
}

function Live({ stream, video }: { stream: MediaStream; video?: RefObject<HTMLVideoElement | null> }) {
  const own = useRef<HTMLVideoElement>(null), ref = video ?? own;
  useLayoutEffect(() => {
    const player = ref.current;
    if (!player) return;
    player.srcObject = stream;
    // Rejects only when the sheet closes first.
    player.play().catch(() => {});
    return () => { player.srcObject = null; };
  }, [stream, ref]);
  return <video ref={ref} muted playsInline />;
}

function Thumb({ photo }: { photo: Photo }) {
  const url = usePhoto(photo, TILE_SIDE);
  return url === null ? null : <img src={url} alt="" draggable={false} />;
}

/// Picture `photo` at `side`, null until it is read. One that cannot be read stays null.
function usePhoto(photo: Photo, side: number): string | null {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    readPhoto(photo, side).then(value => { if (active) setUrl(value); }, () => {});
    return () => { active = false; };
  }, [photo.id, side]);
  return url;
}

function PickMark({ at, pick }: { at: number; pick(): void }) {
  return <button type="button" className="ph-pick" aria-label="Select picture" aria-pressed={at !== -1} onClick={pick}><i>{at === -1 ? "" : at + 1}</i></button>;
}

/// Asks for the next page a little before the end of the grid shows.
function More({ load }: { load(): void }) {
  const end = useRef<HTMLSpanElement>(null), next = useRef(load);
  next.current = load;
  useEffect(() => {
    const el = end.current;
    if (!el) return;
    const seen = new IntersectionObserver(entries => { if (entries.some(entry => entry.isIntersecting)) next.current(); }, { root: el.parentElement, rootMargin: "600px" });
    seen.observe(el);
    return () => seen.disconnect();
  }, []);
  return <span ref={end} className="ph-more" />;
}

/// A page over the whole screen that grows out of the tile at `from`. Back returns to the grid.
function Full({ label, from, back, mark = null, children }: { label: string; from: DOMRect; back(): void; mark?: ReactNode; children: ReactNode }) {
  const page = useRef<HTMLDivElement>(null), counts = useDialogRef<HTMLDivElement>(), leave = useRef(back);
  const dialog = useCallback((el: HTMLDivElement | null) => { page.current = el; return counts(el); }, [counts]);
  leave.current = back;
  useEffect(() => pushLayer(() => leave.current()), []);
  useLayoutEffect(() => {
    const el = page.current;
    if (!el || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const x = from.left + from.width / 2, y = from.top + from.height / 2;
    el.animate([{ transform: `scale(${from.width / innerWidth})`, transformOrigin: `${x}px ${y}px`, opacity: .4 }, { transform: "none", transformOrigin: `${x}px ${y}px`, opacity: 1 }], { duration: 220, easing: "cubic-bezier(.2, .8, .2, 1)" });
  }, []);
  return createPortal(<div ref={dialog} className="ph-full" role="dialog" aria-modal="true" aria-label={label}>
    <header className="dw-head"><button type="button" className="dw-act" aria-label="Back" title="Back" onClick={back}><Icon name="cross" /></button><b />{mark}</header>
    {children}
  </div>, document.body);
}

/// A picture that two fingers zoom. The small one shows until the large one is read.
function Closer({ photo }: { photo: Photo }) {
  const image = usePinchZoom();
  const small = usePhoto(photo, TILE_SIDE), large = usePhoto(photo, VIEW_SIDE);
  return <div className="ph-stage"><img ref={image} src={large ?? small ?? undefined} alt="Picture" draggable={false} /></div>;
}

const zoomStyle = (zoom: number): CSSProperties & { "--zoom": number } => ({ "--zoom": zoom });

function Viewfinder({ stream, take }: { stream: MediaStream; take(picture: string): void }) {
  const video = useRef<HTMLVideoElement>(null);
  const [zoom, setZoom] = useState(1);
  const touches = useRef<Touches>(new Map());

  const down = (event: PointerEvent<HTMLDivElement>) => {
    touches.current.set(event.pointerId, { x: event.clientX, y: event.clientY });
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const move = (event: PointerEvent) => {
    const step = pinchStep(touches.current, event.pointerId, event.clientX, event.clientY);
    if (step) setZoom(before => Math.min(ZOOM_MOST, Math.max(1, before * step.factor)));
  };
  const up = (event: PointerEvent) => { touches.current.delete(event.pointerId); };
  const shoot = () => {
    const picture = video.current && frame(video.current, zoom);
    if (picture) take(picture);
  };

  return <>
    <div className="ph-stage" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up}>
      <div className="ph-finder" style={zoomStyle(zoom)}><Live stream={stream} video={video} /></div>
    </div>
    <footer className="ph-shoot">
      <button type="button" className="ph-zoom" aria-label="Zoom" onClick={() => setZoom(zoom < 2 ? 2 : 1)}>{`${zoom.toFixed(1)}×`}</button>
      <button type="button" className="ph-shutter" aria-label="Take photo" onClick={shoot} />
    </footer>
  </>;
}

/// What the viewfinder shows now as a JPEG: the middle of the camera's picture,
/// `zoom` times closer. Null before the camera's first picture.
function frame(video: HTMLVideoElement, zoom: number): string | null {
  const width = video.videoWidth / zoom, height = video.videoHeight / zoom;
  if (!width || !height) return null;
  const scale = Math.min(1, PIC_SIDE / Math.max(width, height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  const cx = canvas.getContext("2d");
  if (!cx) return null;
  cx.drawImage(video, (video.videoWidth - width) / 2, (video.videoHeight - height) / 2, width, height, 0, 0, canvas.width, canvas.height);
  return canvasJpeg(canvas, .85);
}

const CameraIcon = () => <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M4 8h3l2-3h6l2 3h3a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V9a1 1 0 0 1 1-1z" /><circle cx="12" cy="13" r="3.5" /></svg>;
