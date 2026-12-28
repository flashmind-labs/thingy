// The skin every window draws in: a set of color, corner, font and label
// tokens (dist/skins.css), and how much the windows show. The app saves
// them with its state; localStorage, which all of the app's windows share,
// keeps a copy for each window's first paint.

import {
  LIGHT_SKINS, type Appearance, type Mode, type Reading, type SkinId, type Themes, UNSET,
  clampWidth, importChange, pickSkin, readAppearance, readDetail, readReading, readThemes, shownSkin, themesChange,
} from "./appearance-state.ts";
import { OWN_TITLE_BAR } from "./platform.ts";
import { type WindowTheme, invoke, listen, listenWindowTheme, setWindowTheme } from "./tauri.ts";

const lightMode = "(prefers-color-scheme: light)";
const KEY = "thingy.skin";
const LIGHT_KEY = "thingy.skin.light";
const DARK_KEY = "thingy.skin.dark";

const DETAIL = "thingy.detail";
const READING = "thingy.reading";
const SIDE_WIDTH = "thingy.sideWidth";

const readKept = (): Themes => readThemes({ ...UNSET, skin: stored(KEY), light_skin: stored(LIGHT_KEY), dark_skin: stored(DARK_KEY) });
let current = readKept();

/// The picked themes; the same object until a pick changes them.
export function themes(): Themes {
  return current;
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

/// How a long reply reads. It scrolls until the user picks pages.
export function reading(): Reading {
  return readReading(stored(READING)) ?? "scroll";
}

/// Reads long replies as `reading`, in every chat and window.
export function setReading(reading: Reading) {
  save({ ...UNSET, reading });
}

/// Listeners notified when the active skin changes.
export const skinChanged = new Set<() => void>();

const preferences = new Set<() => void>();

export function subscribeAppearance(listener: () => void) {
  preferences.add(listener);
  return () => { preferences.delete(listener); };
}

/// What the window itself said the system is, while it follows the system;
/// null when `prefers-color-scheme` speaks for it.
let nativeTheme: WindowTheme | null = null;

function systemLight(): boolean {
  return nativeTheme === null ? matchMedia(lightMode).matches : nativeTheme === "light";
}

function apply() {
  current = readKept();
  const next = shownSkin(current, systemLight());

  const changed = document.documentElement.dataset.skin !== next;
  document.documentElement.dataset.skin = next;
  document.documentElement.dataset.detail = detailed() ? "full" : "simple";
  for (const listener of preferences) listener();
  if (changed) for (const listener of skinChanged) listener();

  void syncTitleBar(current.mode === "system" ? null : LIGHT_SKINS.some(s => s.id === next) ? "light" : "dark");
}

/// The theme last asked of the window: null follows the system, as a new window does.
let titleBar: WindowTheme | null = null;

/// Draws the title bar of Windows and Linux in `theme`, or as the system when null.
async function syncTitleBar(theme: WindowTheme | null) {
  if (!OWN_TITLE_BAR || theme === titleBar) return;
  titleBar = theme;
  nativeTheme = null;

  // A fixed theme also changes what `prefers-color-scheme` says in the window,
  // so ask the window what the system is when it follows it again.
  const system = await setWindowTheme(theme).catch(() => null);
  if (theme === null && titleBar === null && system !== null) takeNativeTheme(system);
}

function takeNativeTheme(theme: WindowTheme) {
  if (current.mode !== "system" || theme === nativeTheme) return;
  nativeTheme = theme;
  apply();
}

/// Follows the system, or keeps to the picked light or dark skin, in every window.
export function setMode(mode: Mode) {
  save(themesChange({ ...current, mode }));
}

/// Picks skin `id` for every window. While they follow the system, it is the
/// one for its side.
export function setSkin(id: SkinId) {
  save(themesChange(pickSkin(current, id)));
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
  matchMedia(lightMode).addEventListener("change", e => {
    if (current.mode !== "system") return;
    if (nativeTheme !== null) nativeTheme = e.matches ? "light" : "dark";
    apply();
  });
  if (OWN_TITLE_BAR) void listenWindowTheme(takeNativeTheme).catch(() => {});
  addEventListener("storage", e => { if (e.key === KEY || e.key === LIGHT_KEY || e.key === DARK_KEY || e.key === DETAIL || e.key === READING) apply(); });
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
  return {
    skin: stored(KEY),
    light_skin: stored(LIGHT_KEY),
    dark_skin: stored(DARK_KEY),
    detail: readDetail(stored(DETAIL)),
    reading: readReading(stored(READING)),
    side_width: width === null ? null : clampWidth(width),
  };
}

/// Copies the parts `appearance` sets into this window's copy and draws them.
function keep(appearance: Appearance) {
  try {
    if (appearance.skin !== null) localStorage.setItem(KEY, appearance.skin);
    if (appearance.light_skin !== null) localStorage.setItem(LIGHT_KEY, appearance.light_skin);
    if (appearance.dark_skin !== null) localStorage.setItem(DARK_KEY, appearance.dark_skin);
    if (appearance.detail !== null) localStorage.setItem(DETAIL, appearance.detail);
    if (appearance.reading !== null) localStorage.setItem(READING, appearance.reading);
    if (appearance.side_width !== null) localStorage.setItem(SIDE_WIDTH, String(appearance.side_width));
  } catch { /* kept for this launch only */ }
  apply();
}

function stored(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}
