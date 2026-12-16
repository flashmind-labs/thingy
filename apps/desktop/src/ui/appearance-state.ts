// How the windows look, as the app saves it: the skin, how much they show
// and the sidebar's width. A part the user never picked is null.

export type Detail = "simple" | "full";

export interface Appearance {
  skin: string | null;
  detail: Detail | null;
  side_width: number | null;
}

export const SIDE_MIN = 180;
export const SIDE_MAX = 420;
export const SIDE_DEFAULT = 224;

export const UNSET: Appearance = { skin: null, detail: null, side_width: null };

/// `w` as a width the sidebar may take; anything unreadable is the default.
export function clampWidth(w: number | string | null): number {
  const n = Number(w);
  if (w === null || w === "" || !Number.isFinite(n)) return SIDE_DEFAULT;
  return Math.round(Math.min(SIDE_MAX, Math.max(SIDE_MIN, n)));
}

export function readDetail(value: unknown): Detail | null {
  return value === "simple" || value === "full" ? value : null;
}

/// The appearance in `value` as the app sends it, null when it is not one.
export function readAppearance(value: unknown): Appearance | null {
  if (typeof value !== "object" || value === null) return null;
  const skin: unknown = Reflect.get(value, "skin");
  const width: unknown = Reflect.get(value, "side_width");
  return {
    skin: typeof skin === "string" ? skin : null,
    detail: readDetail(Reflect.get(value, "detail")),
    side_width: typeof width === "number" ? clampWidth(width) : null,
  };
}

/// The parts a window kept from before they were saved, for the parts the
/// app has none of yet; null when there is nothing to hand over.
export function importChange(saved: Appearance, kept: Appearance): Appearance | null {
  const change: Appearance = {
    skin: saved.skin === null ? kept.skin : null,
    detail: saved.detail === null ? kept.detail : null,
    side_width: saved.side_width === null ? kept.side_width : null,
  };
  return change.skin === null && change.detail === null && change.side_width === null ? null : change;
}
