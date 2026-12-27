import { useEffect, useRef, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { decode, decodeImage, type SignIn } from "./qr.ts";

export function Scan({ onRead, onRaw, disabled, main = true }: {
  onRead: (scan: SignIn) => void;
  onRaw?: (value: string) => Promise<boolean>;
  disabled: boolean;
  /// Whether scanning is the page's main button.
  main?: boolean;
}) {
  const [camera, show] = useState(false);
  const [error, fail] = useState("");
  const video = useRef<HTMLVideoElement>(null);
  const captureInput = useRef<HTMLInputElement>(null);
  const received = useRef(onRead);
  received.current = onRead;
  const rawHandler = useRef(onRaw);
  rawHandler.current = onRaw;
  const hasLiveCamera = typeof navigator !== "undefined" && Boolean(navigator.mediaDevices?.getUserMedia);

  async function read(value: string) {
    if (rawHandler.current && await rawHandler.current(value)) {
      fail("");
      return;
    }
    const scan = await invoke<SignIn>("scan_assistant", { value });
    received.current(scan);
    fail("");
  }

  useEffect(() => {
    const player = video.current;
    if (!camera || !player || disabled) return;
    let active = true;
    let stream: MediaStream | null = null;
    let timer = 0;
    const stop = () => stream?.getTracks().forEach(track => track.stop());
    async function start(player: HTMLVideoElement) {
      try {
        stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: { ideal: "environment" } } });
        if (!active) return stop();
        player.srcObject = stream;
        await player.play();
        while (active) {
          const value = await decode(player, player.videoWidth, player.videoHeight);
          if (!active) return;
          if (value) {
            stop();
            await read(value);
            show(false);
            return;
          }
          await new Promise<void>(resolve => { timer = window.setTimeout(resolve, 180); });
        }
      } catch (reason) {
        if (active) {
          fail(stream ? String(reason) : "Camera unavailable. Allow camera access or choose a QR image.");
          show(false);
        }
      }
    }
    const hide = () => { if (document.hidden) show(false); };
    document.addEventListener("visibilitychange", hide);
    void start(player);
    return () => { document.removeEventListener("visibilitychange", hide); active = false; clearTimeout(timer); stop(); };
  }, [camera, disabled]);

  async function image(file: File) {
    try {
      await read(await decodeImage(file));
    } catch (reason) { fail(String(reason)); }
  }

  function startScan() {
    fail("");
    if (hasLiveCamera) {
      show(!camera);
    } else {
      captureInput.current?.click();
    }
  }

  return <>
    {camera && <video ref={video} muted playsInline style={{ width: "100%", maxHeight: 220 }} />}
    <input ref={captureInput} hidden disabled={disabled} type="file" accept="image/*" capture="environment" onChange={event => {
      const file = event.currentTarget.files?.[0];
      event.currentTarget.value = "";
      if (file) void image(file);
    }} />
    <div className="dline">
      <button type="button" className={main ? "dbtn pri" : "dbtn"} disabled={disabled} onClick={startScan}>{camera ? "Cancel scan" : "Scan QR code"}</button>
      {!camera && <label className="dbtn">Open QR image<input hidden disabled={disabled} type="file" accept="image/*" onChange={event => {
        const file = event.currentTarget.files?.[0];
        event.currentTarget.value = "";
        if (file) void image(file);
      }} /></label>}
    </div>
    {error && <div role="alert" className="derr">{error}</div>}
  </>;
}
