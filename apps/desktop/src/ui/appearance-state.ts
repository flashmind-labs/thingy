// How the windows look, as the app saves it: the skin, the light and dark
// ones System switches between, how much they show and the sidebar's width.
// A part the user never picked is null.

export const LIGHT_SKINS = [
  { id: "classic-light", name: "Classic light" },
  { id: "motion", name: "Motion light" },
  { id: "paper", name: "Paper" },
  { id: "solarized", name: "Solarized" },
  { id: "macos", name: "macOS" },
  { id: "warm", name: "Warm" },
] as const;

export const DARK_SKINS = [
  { id: "classic", name: "Classic dark" },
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
] as const;

export type LightSkin = (typeof LIGHT_SKINS)[number]["id"];
export type DarkSkin = (typeof DARK_SKINS)[number]["id"];
export type SkinId = LightSkin | DarkSkin;
export type Mode = "system" | "light" | "dark";

/// The skin of each side, and whether the windows keep to one or follow the system.
export interface Themes {
  mode: Mode;
  light: LightSkin;
  dark: DarkSkin;
}

export type Detail = "simple" | "full";
/// How a long reply reads: all of it by scrolling, or one section at a time.
export type Reading = "scroll" | "pages";

export interface Appearance {
  /// `system`, or the skin the windows keep to.
  skin: string | null;
  light_skin: string | null;
  dark_skin: string | null;
  detail: Detail | null;
  reading: Reading | null;
  side_width: number | null;
}

export const SIDE_MIN = 180;
export const SIDE_MAX = 420;
export const SIDE_DEFAULT = 224;

export const UNSET: Appearance = { skin: null, light_skin: null, dark_skin: null, detail: null, reading: null, side_width: null };

function lightSkin(id: string | null): LightSkin | null {
  return LIGHT_SKINS.find(s => s.id === id)?.id ?? null;
}

function darkSkin(id: string | null): DarkSkin | null {
  return DARK_SKINS.find(s => s.id === id)?.id ?? null;
}

/// The themes `appearance` picks. A side with no pick of its own takes the
/// fixed skin when that is one of its skins, else Classic.
export function readThemes({ skin, light_skin, dark_skin }: Appearance): Themes {
  const light = lightSkin(skin), dark = darkSkin(skin);

  return {
    mode: light !== null ? "light" : dark !== null ? "dark" : "system",
    light: light ?? lightSkin(light_skin) ?? "classic-light",
    dark: dark ?? darkSkin(dark_skin) ?? "classic",
  };
}

/// The skin to draw while the system is light or dark.
export function shownSkin({ mode, light, dark }: Themes, systemLight: boolean): SkinId {
  const side = mode === "system" ? (systemLight ? "light" : "dark") : mode;
  return side === "light" ? light : dark;
}

/// What saves `themes`.
export function themesChange({ mode, light, dark }: Themes): Appearance {
  const skin = mode === "system" ? "system" : mode === "light" ? light : dark;
  return { ...UNSET, skin, light_skin: light, dark_skin: dark };
}

/// `themes` with skin `id` picked: its side changes, and only a fixed mode moves to it.
export function pickSkin(themes: Themes, id: SkinId): Themes {
  const light = lightSkin(id);
  const side: Mode = light !== null ? "light" : "dark";

  return {
    mode: themes.mode === "system" ? "system" : side,
    light: light ?? themes.light,
    dark: darkSkin(id) ?? themes.dark,
  };
}

/// `w` as a width the sidebar may take; anything unreadable is the default.
export function clampWidth(w: number | string | null): number {
  const n = Number(w);
  if (w === null || w === "" || !Number.isFinite(n)) return SIDE_DEFAULT;
  return Math.round(Math.min(SIDE_MAX, Math.max(SIDE_MIN, n)));
}

export function readDetail(value: unknown): Detail | null {
  return value === "simple" || value === "full" ? value : null;
}

export function readReading(value: unknown): Reading | null {
  return value === "scroll" || value === "pages" ? value : null;
}

/// The appearance in `value` as the app sends it, null when it is not one.
export function readAppearance(value: unknown): Appearance | null {
  if (typeof value !== "object" || value === null) return null;
  const text = (key: keyof Appearance): string | null => {
    const part: unknown = Reflect.get(value, key);
    return typeof part === "string" ? part : null;
  };
  const width: unknown = Reflect.get(value, "side_width");
  return {
    skin: text("skin"),
    light_skin: text("light_skin"),
    dark_skin: text("dark_skin"),
    detail: readDetail(Reflect.get(value, "detail")),
    reading: readReading(Reflect.get(value, "reading")),
    side_width: typeof width === "number" ? clampWidth(width) : null,
  };
}

/// `saved` with the parts `change` sets.
export function mergeAppearance(saved: Appearance, change: Appearance): Appearance {
  return {
    skin: change.skin ?? saved.skin,
    light_skin: change.light_skin ?? saved.light_skin,
    dark_skin: change.dark_skin ?? saved.dark_skin,
    detail: change.detail ?? saved.detail,
    reading: change.reading ?? saved.reading,
    side_width: change.side_width ?? saved.side_width,
  };
}

/// The parts a window kept from before they were saved, for the parts the
/// app has none of yet; null when there is nothing to hand over.
export function importChange(saved: Appearance, kept: Appearance): Appearance | null {
  const change: Appearance = {
    skin: saved.skin === null ? kept.skin : null,
    light_skin: saved.light_skin === null ? kept.light_skin : null,
    dark_skin: saved.dark_skin === null ? kept.dark_skin : null,
    detail: saved.detail === null ? kept.detail : null,
    reading: saved.reading === null ? kept.reading : null,
    side_width: saved.side_width === null ? kept.side_width : null,
  };
  return Object.values(change).every(part => part === null) ? null : change;
}
