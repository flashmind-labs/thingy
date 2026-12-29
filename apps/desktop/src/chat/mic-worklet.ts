// Takes the phone's microphone on the audio thread, so a page busy drawing loses none of it.
// `phone-mic.ts` loads it as a file of its own. It posts 16-bit samples, and `null` after the
// last ones once the page posts anything to it.

/// What the audio thread has that a page does not; TypeScript's DOM types leave it out.
declare class AudioWorkletProcessor { readonly port: MessagePort; }
declare function registerProcessor(name: string, processor: new () => AudioWorkletProcessor): void;

/// How many samples go at a time, an eighth of a second.
const CHUNK = 2048;

registerProcessor("microphone", class extends AudioWorkletProcessor {
  private chunk = new Int16Array(CHUNK);
  private filled = 0;
  private ended = false;

  constructor() {
    super();
    this.port.onmessage = () => {
      this.ended = true;
      this.port.postMessage(this.chunk.slice(0, this.filled));
      this.port.postMessage(null);
    };
  }

  process([input]: Float32Array[][]): boolean {
    for (const sample of input?.[0] ?? []) {
      this.chunk[this.filled++] = Math.max(-1, Math.min(1, sample)) * 0x7fff;
      if (this.filled < CHUNK) continue;

      this.port.postMessage(this.chunk);
      this.filled = 0;
    }

    return !this.ended;
  }
});
