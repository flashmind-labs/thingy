// The skin every window draws in: a set of color, corner, font and label
// tokens (dist/skins.css), and how much the windows show. The app saves
// them with its state; localStorage, which all of the app's windows share,
// keeps a copy for each window's first paint.

import { type Appearance, UNSET, clampWidth, importChange, readAppearance, readDetail } from "./appearance-state.ts";
import { invoke, listen } from "./tauri.ts";

export interface Skin {
  id: string;
  name: string;
  /// A color that stands for it in the picker.
  swatch: string;
  light?: boolean;
}

export const SKINS: readonly Skin[] = [
  { id: "motion-dark", name: "Motion dark", swatch: "#28252b" },
  { id: "motion", name: "Motion light", swatch: "#ff90e8", light: true },
  { id: "flashmind", name: "Flashmind", swatch: "#0d161e" },
  { id: "linear", name: "Linear", swatch: "#151617" },
  { id: "classic", name: "Classic", swatch: "#1a2a23" },
  { id: "quiet", name: "Quiet", swatch: "#161b18" },
  { id: "github", name: "GitHub dark", swatch: "#161b22" },
  { id: "zed", name: "Zed", swatch: "#2f343e" },
  { id: "tokyo", name: "Tokyo Night", swatch: "#1f2335" },
  { id: "mocha", name: "Catppuccin Mocha", swatch: "#313244" },
  { id: "nord", name: "Nord", swatch: "#3b4252" },
  { id: "gruvbox", name: "Gruvbox", swatch: "#3c3836" },
  { id: "rosepine", name: "Rose Pine", swatch: "#26233a" },
  { id: "geist", name: "Geist", swatch: "#000" },
  { id: "mono", name: "High contrast", swatch: "#000" },
  { id: "paper", name: "Light", swatch: "#f3f3f1", light: true },
  { id: "solarized", name: "Solarized", swatch: "#eee8d5", light: true },
  { id: "macos", name: "macOS", swatch: "#e9e7ea", light: true },
  { id: "warm", name: "Warm", swatch: "#f3efe8", light: true },
];

export const DEFAULT_SKIN = "motion-dark";
const KEY = "thingy.skin";

const DETAIL = "thingy.detail";
const SIDE_WIDTH = "thingy.sideWidth";

/// The picked skin's id, the default when none or an unknown one is kept.
export function skinId(): string {
  return knownSkin(stored(KEY)) ?? DEFAULT_SKIN;
}

function knownSkin(id: string | null): string | null {
  return SKINS.find(s => s.id === id)?.id ?? null;
}

/// Whether the windows show everything: shortcuts, how long a reply
/// took. Off unless the user asked for it, so the app starts simple.
export function detailed(): boolean {
  return stored(DETAIL) === "full";
}

/// Shows everything, or only what a chat needs, in every window.
export function setDetailed(on: boolean) {
  save({ ...UNSET, detail: on ? "full" : "simple" });
}

/// Listeners notified when the active skin changes.
export const skinChanged = new Set<() => void>();

function apply() {
  const next = skinId();
  const changed = document.documentElement.dataset.skin !== next;
  document.documentElement.dataset.skin = next;
  document.documentElement.dataset.detail = detailed() ? "full" : "simple";
  if (changed) for (const listener of skinChanged) listener();
}

/// Picks skin `id` for every window.
export function setSkin(id: string) {
  save({ ...UNSET, skin: id });
}

/// The sidebar width this window kept, the default when none.
export function sideWidth(): number {
  return clampWidth(stored(SIDE_WIDTH));
}

/// Keeps `width` as the sidebar's for every window and the next launch.
export function setSideWidth(width: number) {
  save({ ...UNSET, side_width: clampWidth(width) });
}

/// Draws this window in the picked skin, and follows picks made in others.
export function followSkin() {
  apply();
  addEventListener("storage", e => { if (e.key === KEY || e.key === DETAIL) apply(); });
  void listen<unknown>("appearance", e => { const saved = readAppearance(e.payload); if (saved) keep(saved); }).catch(() => {});
  void loadSaved();
}

/// Takes the saved appearance, handing over what this window kept from
/// before it was saved.
async function loadSaved() {
  const saved = readAppearance(await invoke("appearance").catch(() => null));
  if (!saved) return;
  const change = importChange(saved, kept());
  const now = change ? readAppearance(await invoke("set_appearance", { change }).catch(() => null)) : saved;
  if (now) keep(now);
}

/// Saves the parts `change` sets, drawing them here at once.
function save(change: Appearance) {
  keep(change);
  invoke("set_appearance", { change }).catch(() => {});
}

/// The appearance this window's copy holds.
function kept(): Appearance {
  const width = stored(SIDE_WIDTH);
  return { skin: knownSkin(stored(KEY)), detail: readDetail(stored(DETAIL)), side_width: width === null ? null : clampWidth(width) };
}

/// Copies the parts `appearance` sets into this window's copy and draws them.
function keep(appearance: Appearance) {
  try {
    if (appearance.skin !== null) localStorage.setItem(KEY, appearance.skin);
    if (appearance.detail !== null) localStorage.setItem(DETAIL, appearance.detail);
    if (appearance.side_width !== null) localStorage.setItem(SIDE_WIDTH, String(appearance.side_width));
  } catch { /* kept for this launch only */ }
  apply();
}

function stored(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}
