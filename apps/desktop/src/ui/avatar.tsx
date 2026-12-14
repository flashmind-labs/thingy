// Thingy's avatar: who it looks like in the sidebar, beside the prompt and in
// Settings. Each one has a loop per mood (dist/avatars). The pick is kept in
// localStorage, which the app's windows share, like the skin.
import { useSyncExternalStore } from "react";

export type AvatarId = "pager" | "clay" | "jelly";
export type Mood = "idle" | "thinking" | "talking";

export interface AvatarChoice {
  id: AvatarId;
  name: string;
}

export const AVATARS: readonly AvatarChoice[] = [
  { id: "pager", name: "Pager" },
  { id: "clay", name: "Clay" },
  { id: "jelly", name: "Jelly" },
];

export const DEFAULT_AVATAR: AvatarId = "pager";
const KEY = "thingy.avatar";
const picked = new Set<() => void>();

/// The picked avatar, the pager when none or an unknown one is kept.
export function avatarId(): AvatarId {
  let kept: string | null = null;
  try { kept = localStorage.getItem(KEY); } catch {}

  return AVATARS.find(avatar => avatar.id === kept)?.id ?? DEFAULT_AVATAR;
}

/// Picks avatar `id` for every window.
export function setAvatar(id: AvatarId) {
  try { localStorage.setItem(KEY, id); } catch {}
  for (const listener of picked) listener();
}

function subscribe(listener: () => void) {
  const stored = (event: StorageEvent) => { if (event.key === KEY) listener(); };
  picked.add(listener);
  addEventListener("storage", stored);

  return () => {
    picked.delete(listener);
    removeEventListener("storage", stored);
  };
}

/// The picked avatar, following picks made here and in other windows.
export function useAvatar(): AvatarId {
  return useSyncExternalStore(subscribe, avatarId, avatarId);
}

/// Thingy's face, playing the loop for `mood`. It is decoration: the text beside it says what Thingy is doing.
export function AvatarFace({ mood, id = null, className = "" }: { mood: Mood; id?: AvatarId | null; className?: string }) {
  const own = useAvatar();

  return <img className={className ? `davatar ${className}` : "davatar"} src={`avatars/${id ?? own}-${mood}.webp`} alt="" aria-hidden="true" draggable={false} />;
}
