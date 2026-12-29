// The phone's microphone. The native side opens the microphone itself on a
// Mac only, so on a phone the page records and sends it the sound.
import { MOBILE } from "../ui/platform.ts";
import { invoke, IS_TAURI, logError } from "../ui/tauri.ts";

/// Whether the page records for the native side.
export const PAGE_RECORDS = IS_TAURI && MOBILE;

/// The rate the server's live transcription takes.
const RATE = 16_000;
/// How many samples come at a time where the page takes them itself, a quarter of a second: sound
/// is lost when the page is busy for longer.
const CHUNK = 4096;
/// How long the last sound may take to come from the audio thread, which stops with the app hidden.
const LAST_SOUND_MS = 500;

export interface PhoneMic {
  /// Sends what was heard so far and all that comes, once `begun` resolves.
  sendAfter(begun: Promise<unknown>): void;
  /// Lets go of the microphone; resolves once all it heard was sent.
  finish(): Promise<void>;
  /// Lets go of the microphone and drops what was not sent.
  close(): void;
}

/// The node that hears the microphone, and how to get what it still holds.
interface Ear { node: AudioNode; last(): Promise<void> }

/// Listens on the audio thread, or on the page where the web view does not load the worklet.
async function listen(context: AudioContext, heard: (samples: Int16Array) => void): Promise<Ear> {
  try {
    await context.audioWorklet.addModule("mic-worklet.js");
  } catch (error) {
    logError(`the microphone is heard on the page, as its worklet did not load: ${error}`);
    const node = context.createScriptProcessor(CHUNK, 1, 1);
    node.onaudioprocess = event => heard(pcm16(event.inputBuffer.getChannelData(0)));
    return { node, last: () => Promise.resolve() };
  }

  const node = new AudioWorkletNode(context, "microphone", { channelCount: 1, channelCountMode: "explicit" });
  let ended = () => {};
  node.port.onmessage = ({ data }: MessageEvent<Int16Array<ArrayBuffer> | null>) => {
    if (data) heard(data);
    else ended();
  };
  return {
    node,
    last: () => new Promise(resolve => {
      ended = resolve;
      setTimeout(resolve, LAST_SOUND_MS);
      node.port.postMessage("end");
    }),
  };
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
  let ear: Ear | null = null;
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
    ear = await listen(context, samples => { waiting.push(samples); flush(); });
    context.createMediaStreamSource(stream).connect(ear.node);
    // Only a node that leads to the speaker runs; this one plays nothing.
    ear.node.connect(context.destination);
    await context.resume();
  } catch (error) {
    release();
    throw error;
  }
  document.addEventListener("visibilitychange", hidden);

  return {
    sendAfter(begun) { started = begun; flush(); },
    async finish() { await ear?.last(); release(); flush(); await sending; },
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
