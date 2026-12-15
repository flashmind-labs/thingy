// Live mode's sounds: short, quiet tones (about -24 dB, under 200 ms) made in the page, so no audio files ship.
// Ready once the microphone sends its first sound, so it never plays before live mode can hear; a tick when a request is taken, a chime when a reply is done, a fall when it stops or
// leaves, and a low pair when something failed. None plays while the user talks, and Settings turns them off.

import type { PanelView } from "./pill-state.ts";

export type Earcon = "ready" | "got" | "done" | "off" | "error";

/// The sound for live mode's view going from `was` (null when live mode just started) to `now`: ready when the
/// microphone sent its first sound, done when a reply ends.
export function earconForView(was: PanelView | null, now: PanelView): Earcon | null {
  if (now.title === null && now.ready && !(was?.ready ?? false)) return "ready";
  if (was === null) return null;
  const busy = (view: PanelView) => view.phase === "thinking" || view.phase === "speaking";
  const answered = !!(now.reply.trim() || now.line?.trim() || now.rows.length > 0);
  return busy(was) && now.phase === "listening" && answered ? "done" : null;
}

/// The sound for a toast: a fall when live mode stopped what it did, a low pair when something failed.
export function earconForToast(text: string, bad: boolean): Earcon | null {
  if (bad) return "error";
  return text === "Stopped" || text === "Cancelled" ? "off" : null;
}

/// Whether `view` lets a sound play: the user is not talking, and sounds are on.
export function mayPlay(view: PanelView | null): boolean {
  if (view === null) return true;
  if (!view.sounds) return false;
  return view.phase !== "holding" && !view.words.trim() && !view.partial.trim();
}

interface Tone { freqs: number[]; dur: number; gap: number; type: OscillatorType; vol: number }

const TONES: Record<Earcon, Tone> = {
  ready: { freqs: [660, 990], dur: 0.09, gap: 0.06, type: "sine", vol: 0.06 },
  got: { freqs: [880], dur: 0.05, gap: 0, type: "triangle", vol: 0.05 },
  done: { freqs: [990, 1320], dur: 0.08, gap: 0.07, type: "sine", vol: 0.06 },
  off: { freqs: [880, 590], dur: 0.09, gap: 0.06, type: "sine", vol: 0.06 },
  error: { freqs: [300, 240], dur: 0.12, gap: 0.1, type: "triangle", vol: 0.06 },
};

let context: AudioContext | null = null;

/// The page's audio, made and resumed on first use. A context made with no click on the page can start suspended,
/// so `prime` also runs on the first press of the robot.
function audioContext(): AudioContext | null {
  if (typeof AudioContext === "undefined") return null;
  const audio = context ??= new AudioContext();
  if (audio.state === "suspended") void audio.resume().catch(() => {});
  return audio;
}

/// Readies the page's audio, so the first sound plays on time.
export function prime(): void {
  audioContext();
}

/// Plays `earcon`. A page with no Web Audio stays quiet.
export function play(earcon: Earcon): void {
  const audio = audioContext();
  if (!audio) return;
  const { freqs, dur, gap, type, vol } = TONES[earcon];
  let at = audio.currentTime + 0.01;

  for (const freq of freqs) {
    const tone = audio.createOscillator(), gain = audio.createGain();
    tone.type = type;
    tone.frequency.value = freq;
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(vol, at + 0.01);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + dur);
    tone.connect(gain).connect(audio.destination);
    tone.start(at);
    tone.stop(at + dur + 0.02);
    at += gap;
  }
}
