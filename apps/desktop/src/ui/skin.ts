// The skin every window draws in: a set of color, corner, font and label
// tokens (dist/skins.css), and how much the windows show. The app saves
// them with its state; localStorage, which all of the app's windows share,
// keeps a copy for each window's first paint.

import { type Appearance, UNSET, clampWidth, importChange, readAppearance, readDetail } from "./appearance-state.ts";
import { invoke, listen } from "./tauri.ts";

export const MODES = [
  { id: "system", name: "System" },
  { id: "classic-light", name: "Classic light" },
  { id: "classic", name: "Classic dark" },
] as const;

export const PALETTES = [
  { id: "motion", name: "Motion light" },
  { id: "motion-dark", name: "Motion dark" },
  { id: "flashmind", name: "Flashmind" },
  { id: "linear", name: "Linear" },
  { id: "quiet", name: "Quiet" },
  { id: "github", name: "GitHub dark" },
  { id: "zed", name: "Zed" },
  { id: "tokyo", name: "Tokyo Night" },
  { id: "mocha", name: "Catppuccin Mocha" },
  { id: "nord", name: "Nord" },
  { id: "gruvbox", name: "Gruvbox" },
  { id: "rosepine", name: "Rose Pine" },
  { id: "geist", name: "Geist" },
  { id: "mono", name: "High contrast" },
  { id: "paper", name: "Light" },
  { id: "solarized", name: "Solarized" },
  { id: "macos", name: "macOS" },
  { id: "warm", name: "Warm" },
] as const;

type SkinId = (typeof MODES | typeof PALETTES)[number]["id"];
const SKINS = [...MODES, ...PALETTES];
const darkMode = "(prefers-color-scheme: dark)";
const KEY = "thingy.skin";

const DETAIL = "thingy.detail";
const SIDE_WIDTH = "thingy.sideWidth";

/// The picked skin's id, the default when none or an unknown one is kept.
export function skinId(): SkinId {
  return knownSkin(stored(KEY)) ?? "system";
}

function knownSkin(id: string | null): SkinId | null {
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

const preferences = new Set<() => void>();

export function subscribeAppearance(listener: () => void) {
  preferences.add(listener);
  return () => { preferences.delete(listener); };
}

function apply() {
  const picked = skinId();
  const next = picked === "system" ? (matchMedia(darkMode).matches ? "classic" : "classic-light") : picked;

  const changed = document.documentElement.dataset.skin !== next;
  document.documentElement.dataset.skin = next;
  document.documentElement.dataset.detail = detailed() ? "full" : "simple";
  for (const listener of preferences) listener();
  if (changed) for (const listener of skinChanged) listener();
}

/// Picks skin `id` for every window.
export function setSkin(id: SkinId) {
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
  matchMedia(darkMode).addEventListener("change", () => {
    if (skinId() === "system") apply();
  });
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
