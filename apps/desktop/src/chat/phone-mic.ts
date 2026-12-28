// The phone's microphone. The native side opens the microphone itself on a
// Mac only, so on a phone the page records and sends it the sound.
import { MOBILE } from "../ui/platform.ts";
import { invoke, IS_TAURI } from "../ui/tauri.ts";

/// Whether the page records for the native side.
export const PAGE_RECORDS = IS_TAURI && MOBILE;

/// The rate the server's live transcription takes.
const RATE = 16_000;
/// How many samples come at a time, a quarter of a second: a busy page has that long to take them.
const CHUNK = 4096;

export interface PhoneMic {
  /// Sends what was heard so far and all that comes, once `begun` resolves.
  sendAfter(begun: Promise<unknown>): void;
  /// Lets go of the microphone; resolves once all it heard was sent.
  finish(): Promise<void>;
  /// Lets go of the microphone and drops what was not sent.
  close(): void;
}

/// Opens the microphone, which asks the user the first time. `onHidden` runs
/// when the app leaves the screen, where the phone stops the sound.
export async function openPhoneMic(onHidden: () => void): Promise<PhoneMic> {
  // Made before the wait, while the tap still lets the page run sound.
  const context = new AudioContext({ sampleRate: RATE });
  let stream: MediaStream | null = null;
  const release = () => {
    document.removeEventListener("visibilitychange", hidden);
    stream?.getTracks().forEach(track => track.stop());
    if (context.state !== "closed") void context.close();
  };
  const hidden = () => { if (document.hidden) onHidden(); };
  let waiting: Int16Array[] = [];
  let sending: Promise<void> | null = null;
  let started: Promise<unknown> | null = null;

  // One call at a time keeps the sound in order.
  const pump = async () => {
    await started;
    while (waiting.length) {
      const chunks = waiting;
      waiting = [];
      await invoke("dictation_audio", { pcm: base64(chunks) });
    }
  };
  const flush = () => {
    if (started === null) return;
    // A dictation that ended takes no more sound, and says why itself.
    sending ??= pump().catch(() => { waiting = []; }).finally(() => { sending = null; });
  };

  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    // An audio worklet would load a script of its own, which not every web view does from an app's files.
    const heard = context.createScriptProcessor(CHUNK, 1, 1);
    heard.onaudioprocess = event => { waiting.push(pcm16(event.inputBuffer.getChannelData(0))); flush(); };
    context.createMediaStreamSource(stream).connect(heard);
    // Only a node that leads to the speaker runs; this one plays nothing.
    heard.connect(context.destination);
    await context.resume();
  } catch (error) {
    release();
    throw error;
  }
  document.addEventListener("visibilitychange", hidden);

  return {
    sendAfter(begun) { started = begun; flush(); },
    async finish() { release(); flush(); await sending; },
    close() { release(); waiting = []; },
  };
}

/// Why the microphone did not open, for the user.
export function micProblem(error: unknown): string {
  switch (error instanceof DOMException ? error.name : "") {
    case "NotAllowedError": return "Allow the microphone for Thingy in your phone's settings, then try again.";
    case "NotFoundError": return "No microphone found.";
    case "NotReadableError": return "Another app is using the microphone.";
    default: return "The microphone did not start. Try again in a moment.";
  }
}

/// `samples` as 16-bit PCM, little-endian as every phone is.
function pcm16(samples: Float32Array): Int16Array {
  return Int16Array.from(samples, sample => Math.max(-1, Math.min(1, sample)) * 0x7fff);
}

function base64(chunks: Int16Array[]): string {
  let text = "";
  for (const chunk of chunks) text += String.fromCharCode(...new Uint8Array(chunk.buffer));
  return btoa(text);
}
