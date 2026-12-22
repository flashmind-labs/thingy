import { useEffect, useEffectEvent, useRef, useState } from "react";
import { Check, X } from "lucide-react";
import { transcribe } from "./media";

// The server refuses more than a minute, and encoders add a little at the end.
const maxSeconds = 58;
const barCount = 32;
const silence = Array.from({ length: barCount }, () => 0);

type Phase = "starting" | "recording" | "transcribing";

/// Records in the app while it is mounted, then hands over the words it heard.
export function Recorder({
  onWords,
  onError,
  onClose,
}: {
  onWords: (words: string) => void;
  onError: (message: string) => void;
  onClose: () => void;
}) {
  const [phase, setPhase] = useState<Phase>("starting");
  const [seconds, setSeconds] = useState(0);
  const [levels, setLevels] = useState(silence);
  const recorder = useRef<MediaRecorder | null>(null);
  const discarded = useRef(false);

  const heard = useEffectEvent(async (recording: Blob) => {
    setPhase("transcribing");

    try {
      const words = (await transcribe(recording)).trim();
      if (discarded.current) return;

      if (words) onWords(words);
      else onError("No speech heard. Try again.");
    } catch (error) {
      if (!discarded.current) onError(problem(error));
    }

    if (!discarded.current) onClose();
  });
  const failed = useEffectEvent((error: unknown) => {
    onError(problem(error));
    onClose();
  });

  useEffect(() => {
    let mounted = true;
    let release = () => {};

    async function record() {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      const stopTracks = () => stream.getTracks().forEach((t) => t.stop());
      release = stopTracks;

      if (!mounted) {
        stopTracks();
        return;
      }

      const context = new AudioContext();
      const analyser = context.createAnalyser();
      analyser.fftSize = 1024;
      context.createMediaStreamSource(stream).connect(analyser);
      void context.resume();

      const media = new MediaRecorder(stream);
      const chunks: Blob[] = [];
      const started = performance.now();
      const samples = new Uint8Array(analyser.fftSize);
      const timer = window.setInterval(() => {
        analyser.getByteTimeDomainData(samples);
        const peak = samples.reduce(
          (max, sample) => Math.max(max, Math.abs(sample - 128) / 128),
          0,
        );
        const elapsed = (performance.now() - started) / 1000;
        setLevels((all) => [...all.slice(1), Math.min(1, peak * 1.8)]);
        setSeconds(Math.floor(elapsed));

        if (elapsed >= maxSeconds) finish();
      }, 90);

      function finish() {
        if (media.state !== "inactive") media.stop();
      }
      function hidden() {
        if (document.hidden) finish();
      }
      release = () => {
        window.clearInterval(timer);
        document.removeEventListener("visibilitychange", hidden);
        stopTracks();
        if (context.state !== "closed") void context.close();
      };

      document.addEventListener("visibilitychange", hidden);
      media.ondataavailable = (event) => chunks.push(event.data);
      media.onstop = () => {
        release();
        if (mounted && !discarded.current)
          void heard(new Blob(chunks, { type: media.mimeType }));
      };
      media.start();
      recorder.current = media;
      setPhase("recording");
    }

    record().catch((error: unknown) => {
      release();
      if (mounted) failed(error);
    });

    return () => {
      mounted = false;
      release();
    };
  }, []);

  return (
    <div className="recorder" role="group" aria-label="Dictation">
      <button
        type="button"
        className="round"
        aria-label="Cancel dictation"
        onClick={() => {
          discarded.current = true;
          onClose();
        }}
      >
        <X size={20} />
      </button>
      {phase === "recording" ? (
        <>
          <div className="levels" aria-hidden="true">
            {levels.map((level, i) => (
              <i key={i} style={{ height: `${8 + level * 92}%` }} />
            ))}
          </div>
          <time>0:{String(seconds).padStart(2, "0")}</time>
        </>
      ) : (
        <span className="recorder-note" role="status">
          {phase === "starting" ? "Starting microphone…" : "Writing it down…"}
        </span>
      )}
      <button
        type="button"
        className="round go"
        aria-label="Use recording"
        disabled={phase !== "recording"}
        onClick={() => recorder.current?.stop()}
      >
        <Check size={20} />
      </button>
    </div>
  );
}

function problem(error: unknown) {
  if (error instanceof DOMException) {
    switch (error.name) {
      case "NotAllowedError":
        return "Allow the microphone for Thingy in your phone settings, then try again.";
      case "NotFoundError":
        return "No microphone found.";
      case "NotReadableError":
        return "Another app is using the microphone.";
    }
  }

  return error instanceof Error ? error.message : String(error);
}
